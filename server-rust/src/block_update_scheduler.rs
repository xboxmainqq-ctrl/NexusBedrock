//! Nukkit-MOT scheduled block update queue semantics.
//!
//! The queue is ordered by absolute world tick; ordering within a tick is unspecified.
//! Duplicate identity is position + block state (delay and priority do not participate).
use crate::block_ticks::PendingBlockTick;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
struct QueuedTick {
    tick: i64,
    sequence: u64,
    entry: PendingBlockTick,
}

#[derive(Debug, Clone, Default)]
pub struct BlockUpdateScheduler {
    last_tick: i64,
    next_sequence: u64,
    buckets: BTreeMap<i64, Vec<QueuedTick>>,
    active_batch: Vec<PendingBlockTick>,
}

impl BlockUpdateScheduler {
    pub fn new(current_tick: i64) -> Self {
        Self {
            last_tick: current_tick,
            next_sequence: 0,
            buckets: BTreeMap::new(),
            active_batch: Vec::new(),
        }
    }

    /// Schedules an entry at an absolute world tick. Like Nukkit-MOT, updates
    /// requested for the current/past tick are deferred until at least next tick.
    pub fn schedule(&mut self, absolute_tick: i64, entry: PendingBlockTick) -> bool {
        if self.contains(&entry) {
            return false;
        }
        let tick = absolute_tick.max(self.last_tick.saturating_add(1));
        let queued = QueuedTick {
            tick,
            sequence: self.next_sequence,
            entry,
        };
        self.next_sequence = self.next_sequence.wrapping_add(1);
        self.buckets.entry(tick).or_default().push(queued);
        true
    }

    /// Restores a persisted relative delay against the supplied current world tick.
    pub fn restore(&mut self, current_tick: i64, entry: PendingBlockTick) -> bool {
        let absolute_tick = current_tick.saturating_add(i64::from(entry.delay));
        self.schedule(absolute_tick, entry)
    }

    pub fn contains(&self, entry: &PendingBlockTick) -> bool {
        self.buckets
            .values()
            .flatten()
            .any(|queued| same_identity(&queued.entry, entry))
    }

    pub fn cancel(&mut self, entry: &PendingBlockTick) -> bool {
        let mut removed = false;
        self.buckets.retain(|_, bucket| {
            if let Some(index) = bucket
                .iter()
                .position(|queued| same_identity(&queued.entry, entry))
            {
                bucket.remove(index);
                removed = true;
            }
            !bucket.is_empty()
        });
        removed
    }

    /// Requeues work whose block position is not currently loaded. Nukkit-MOT
    /// retries it with delay zero, which resolves to the next world tick.
    pub fn reschedule_unloaded(&mut self, entry: PendingBlockTick) -> bool {
        self.schedule(self.last_tick, entry)
    }

    /// Reports whether an entry belongs to the batch currently being executed.
    ///
    /// Nukkit-MOT removes a due bucket from the pending index before invoking block
    /// callbacks, but exposes that active batch through isBlockTickPending.
    pub fn is_active_tick_pending(&self, entry: &PendingBlockTick) -> bool {
        self.active_batch
            .iter()
            .any(|active| same_identity(active, entry))
    }

    /// Ends the active callback batch. Scheduling from a callback remains pending
    /// independently and is not erased when this batch is completed.
    pub fn finish_due_batch(&mut self) {
        self.active_batch.clear();
    }

    pub fn pending_count(&self) -> usize {
        self.buckets.values().map(Vec::len).sum()
    }

    pub fn last_tick(&self) -> i64 {
        self.last_tick
    }

    /// Returns due work in tick-bucket order. Nukkit-MOT stores each bucket in a concurrent
    /// hash set, so priority is persisted but does not define a guaranteed execution order.
    pub fn drain_due(&mut self, current_tick: i64) -> Vec<PendingBlockTick> {
        let due_keys: Vec<i64> = self
            .buckets
            .range(..=current_tick)
            .map(|(tick, _)| *tick)
            .collect();
        let mut due = Vec::new();
        for tick in due_keys {
            if let Some(mut bucket) = self.buckets.remove(&tick) {
                due.extend(bucket.into_iter().map(|queued| queued.entry));
            }
        }
        self.last_tick = current_tick;
        self.active_batch = due.clone();
        due
    }

    /// Returns the pending ticks in the Nukkit-MOT chunk-save area (chunk plus 2 blocks).
    pub fn pending_for_chunk(&self, chunk_x: i32, chunk_z: i32) -> Vec<PendingBlockTick> {
        let min_x = (chunk_x << 4) - 2;
        let max_x = min_x + 18;
        let min_z = (chunk_z << 4) - 2;
        let max_z = min_z + 18;
        let mut result: Vec<&QueuedTick> = self
            .buckets
            .values()
            .flatten()
            .filter(|queued| {
                queued.entry.x >= min_x
                    && queued.entry.x < max_x
                    && queued.entry.z >= min_z
                    && queued.entry.z < max_z
            })
            .collect();
        result.sort_by_key(|queued| (queued.tick, queued.sequence));
        result
            .into_iter()
            .map(|queued| {
                let mut entry = queued.entry.clone();
                entry.delay = queued.tick.saturating_sub(self.last_tick) as i32;
                entry
            })
            .collect()
    }
}

fn same_identity(left: &PendingBlockTick, right: &PendingBlockTick) -> bool {
    left.x == right.x
        && left.y == right.y
        && left.z == right.z
        && block_identity_matches(left, right)
}

fn block_identity_matches(left: &PendingBlockTick, right: &PendingBlockTick) -> bool {
    fn modern_name(tick: &PendingBlockTick) -> Option<&str> {
        let Some(crate::nbt::NbtValue::Compound(state)) = &tick.block_state else {
            return None;
        };
        state.iter().find_map(|(key, value)| {
            if key == "name" {
                if let crate::nbt::NbtValue::String(name) = value {
                    return Some(name.as_str());
                }
            }
            None
        })
    }

    match (modern_name(left), modern_name(right)) {
        (Some(left), Some(right)) => left == right,
        (None, None) => left.legacy_tile_id == right.legacy_tile_id,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::NbtValue;

    fn tick(x: i32, delay: i32, priority: i32) -> PendingBlockTick {
        PendingBlockTick {
            x,
            y: 64,
            z: 0,
            delay,
            priority,
            block_state: Some(NbtValue::Compound(vec![(
                "name".into(),
                NbtValue::String("minecraft:fire".into()),
            )])),
            legacy_tile_id: None,
        }
    }

    #[test]
    fn defers_current_tick_and_drains_due_entries() {
        let mut queue = BlockUpdateScheduler::new(10);
        assert!(queue.schedule(10, tick(1, 0, 5)));
        assert!(queue.schedule(12, tick(2, 0, 2)));
        assert!(queue.schedule(12, tick(3, 0, 1)));
        assert!(queue.drain_due(10).is_empty());
        let due = queue.drain_due(12);
        assert_eq!(
            due.iter().map(|entry| entry.x).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert_eq!(queue.pending_count(), 0);
    }

    #[test]
    fn deduplicates_by_position_and_block_state_not_time_or_priority() {
        let mut queue = BlockUpdateScheduler::new(0);
        assert!(queue.schedule(5, tick(7, 0, 0)));
        assert!(!queue.schedule(20, tick(7, 99, 4)));
        assert_eq!(queue.pending_count(), 1);
    }

    #[test]
    fn deduplicates_same_block_name_even_when_state_properties_differ() {
        let mut queue = BlockUpdateScheduler::new(0);
        let mut first = tick(7, 0, 0);
        first.block_state = Some(NbtValue::Compound(vec![
            ("name".into(), NbtValue::String("minecraft:fire".into())),
            (
                "states".into(),
                NbtValue::Compound(vec![("age".into(), NbtValue::Int(1))]),
            ),
        ]));
        let mut second = tick(7, 20, 3);
        second.block_state = Some(NbtValue::Compound(vec![
            ("name".into(), NbtValue::String("minecraft:fire".into())),
            (
                "states".into(),
                NbtValue::Compound(vec![("age".into(), NbtValue::Int(2))]),
            ),
        ]));
        assert!(queue.schedule(5, first));
        assert!(!queue.schedule(20, second));
        assert_eq!(queue.pending_count(), 1);
    }

    #[test]
    fn cancel_removes_pending_identity() {
        let mut queue = BlockUpdateScheduler::new(0);
        let entry = tick(4, 0, 0);
        queue.schedule(5, entry.clone());
        assert!(queue.cancel(&entry));
        assert!(!queue.cancel(&entry));
        assert_eq!(queue.pending_count(), 0);
    }

    #[test]
    fn unloaded_due_entry_can_be_requeued_for_next_tick() {
        let mut queue = BlockUpdateScheduler::new(0);
        let entry = tick(4, 0, 0);
        queue.schedule(1, entry.clone());
        let due = queue.drain_due(1);
        assert_eq!(due, vec![entry.clone()]);
        assert!(queue.reschedule_unloaded(entry));
        assert!(queue.drain_due(1).is_empty());
        assert_eq!(queue.drain_due(2).len(), 1);
    }

    #[test]
    fn active_batch_is_visible_but_not_pending_and_allows_reentrant_schedule() {
        let mut queue = BlockUpdateScheduler::new(0);
        let entry = tick(4, 0, 0);
        assert!(queue.schedule(1, entry.clone()));

        let active = queue.drain_due(1);
        assert_eq!(active, vec![entry.clone()]);
        assert!(queue.is_active_tick_pending(&entry));
        assert!(!queue.contains(&entry));
        assert_eq!(queue.pending_count(), 0);

        // A callback may schedule the same block again after its old entry left
        // the global pending index.
        assert!(queue.schedule(2, entry.clone()));
        assert!(queue.contains(&entry));
        assert!(queue.is_active_tick_pending(&entry));
        queue.finish_due_batch();
        assert!(!queue.is_active_tick_pending(&entry));
        assert!(queue.contains(&entry));
        assert_eq!(queue.drain_due(2), vec![entry]);
    }

    #[test]
    fn restore_applies_relative_delay_and_chunk_snapshot_margin() {
        let mut queue = BlockUpdateScheduler::new(100);
        queue.restore(100, tick(14, 5, 0));
        queue.restore(100, tick(40, 5, 0));
        let snapshot = queue.pending_for_chunk(1, 0);
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].x, 14);
        assert_eq!(snapshot[0].delay, 5);
    }
}
