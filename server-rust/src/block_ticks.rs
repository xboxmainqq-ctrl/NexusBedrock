//! Nukkit-MOT scheduled block-tick queue NBT codec.

use crate::nbt::{self, NbtValue};

#[derive(Debug, Clone, PartialEq)]
pub struct PendingBlockTick {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// Delay relative to the tick at which this queue snapshot is restored.
    pub delay: i32,
    pub priority: i32,
    /// Modern vanilla block-state compound. Legacy tile IDs are retained separately.
    pub block_state: Option<NbtValue>,
    pub legacy_tile_id: Option<i8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockTickError {
    Nbt(nbt::NbtError),
    InvalidRoot,
    MissingField(&'static str),
    InvalidField(&'static str),
    InvalidEntry,
}

impl std::fmt::Display for BlockTickError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Nbt(error) => write!(formatter, "block tick NBT error: {error:?}"),
            Self::InvalidRoot => formatter.write_str("block tick queue root is not a compound"),
            Self::MissingField(field) => write!(formatter, "block tick queue missing {field}"),
            Self::InvalidField(field) => write!(formatter, "invalid block tick field {field}"),
            Self::InvalidEntry => formatter.write_str("invalid block tick entry"),
        }
    }
}

impl std::error::Error for BlockTickError {}

impl From<nbt::NbtError> for BlockTickError {
    fn from(error: nbt::NbtError) -> Self {
        Self::Nbt(error)
    }
}

fn field<'a>(entries: &'a [(String, NbtValue)], name: &str) -> Option<&'a NbtValue> {
    entries
        .iter()
        .find_map(|(key, value)| (key == name).then_some(value))
}

fn int_field(entries: &[(String, NbtValue)], name: &'static str) -> Result<i32, BlockTickError> {
    match field(entries, name) {
        Some(NbtValue::Int(value)) => Ok(*value),
        Some(_) => Err(BlockTickError::InvalidField(name)),
        None => Err(BlockTickError::MissingField(name)),
    }
}

fn long_field(entries: &[(String, NbtValue)], name: &'static str) -> Result<i64, BlockTickError> {
    match field(entries, name) {
        Some(NbtValue::Long(value)) => Ok(*value),
        Some(NbtValue::Int(value)) => Ok(i64::from(*value)),
        Some(_) => Err(BlockTickError::InvalidField(name)),
        None => Err(BlockTickError::MissingField(name)),
    }
}

/// Decodes the little-endian NBT queue written under Bedrock's PENDING_TICKS key.
pub fn decode_block_tick_queue(bytes: &[u8]) -> Result<Vec<PendingBlockTick>, BlockTickError> {
    let (_, root) = nbt::decode_root(bytes)?;
    let NbtValue::Compound(root) = root else {
        return Err(BlockTickError::InvalidRoot);
    };
    let current_tick = match field(&root, "currentTick") {
        Some(NbtValue::Int(value)) => *value,
        None => 0,
        Some(_) => return Err(BlockTickError::InvalidField("currentTick")),
    };
    let tick_list = match field(&root, "tickList") {
        Some(NbtValue::List(entries)) => entries,
        None => return Err(BlockTickError::MissingField("tickList")),
        Some(_) => return Err(BlockTickError::InvalidField("tickList")),
    };

    let mut ticks = Vec::with_capacity(tick_list.len());
    for entry in tick_list {
        let NbtValue::Compound(entry) = entry else {
            return Err(BlockTickError::InvalidEntry);
        };
        let block_state = match field(entry, "blockState") {
            Some(NbtValue::Compound(state)) if field(state, "name").is_some() => {
                Some(NbtValue::Compound(state.clone()))
            }
            Some(NbtValue::Compound(_)) | None => None,
            Some(_) => return Err(BlockTickError::InvalidField("blockState")),
        };
        let legacy_tile_id = match field(entry, "tileID") {
            Some(NbtValue::Byte(value)) => Some(*value),
            Some(_) => return Err(BlockTickError::InvalidField("tileID")),
            None => None,
        };
        if block_state.is_none() && legacy_tile_id.is_none() {
            // Nukkit skips entries whose block can no longer be identified.
            continue;
        }
        let delay = long_field(entry, "time")?.wrapping_sub(i64::from(current_tick)) as i32;
        let priority = match field(entry, "p") {
            Some(NbtValue::Int(value)) => *value,
            None => 0,
            Some(_) => return Err(BlockTickError::InvalidField("p")),
        };
        ticks.push(PendingBlockTick {
            x: int_field(entry, "x")?,
            y: int_field(entry, "y")?,
            z: int_field(entry, "z")?,
            delay,
            priority,
            block_state,
            legacy_tile_id,
        });
    }
    Ok(ticks)
}

/// Encodes pending ticks using Nukkit-MOT's currentTick=0 snapshot convention.
pub fn encode_block_tick_queue(
    ticks: &[PendingBlockTick],
) -> Result<Option<Vec<u8>>, BlockTickError> {
    if ticks.is_empty() {
        return Ok(None);
    }
    let mut list = Vec::with_capacity(ticks.len());
    for tick in ticks {
        let mut entry = vec![
            ("x".into(), NbtValue::Int(tick.x)),
            ("y".into(), NbtValue::Int(tick.y)),
            ("z".into(), NbtValue::Int(tick.z)),
        ];
        if let Some(state) = &tick.block_state {
            if !matches!(state, NbtValue::Compound(_)) {
                return Err(BlockTickError::InvalidField("blockState"));
            }
            entry.push(("blockState".into(), state.clone()));
        } else if let Some(tile_id) = tick.legacy_tile_id {
            entry.push(("tileID".into(), NbtValue::Byte(tile_id)));
        } else {
            return Err(BlockTickError::InvalidEntry);
        }
        entry.push(("time".into(), NbtValue::Long(i64::from(tick.delay))));
        if tick.priority != 0 {
            entry.push(("p".into(), NbtValue::Int(tick.priority)));
        }
        list.push(NbtValue::Compound(entry));
    }
    let root = NbtValue::Compound(vec![
        ("currentTick".into(), NbtValue::Int(0)),
        ("tickList".into(), NbtValue::List(list)),
    ]);
    Ok(Some(nbt::encode_root("", &root)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_modern_block_tick_queue_and_optional_priority() {
        let ticks = vec![
            PendingBlockTick {
                x: -12,
                y: 64,
                z: 31,
                delay: 20,
                priority: 2,
                block_state: Some(NbtValue::Compound(vec![
                    ("name".into(), NbtValue::String("minecraft:fire".into())),
                    ("states".into(), NbtValue::Compound(Vec::new())),
                ])),
                legacy_tile_id: None,
            },
            PendingBlockTick {
                x: 1,
                y: -4,
                z: 2,
                delay: -3,
                priority: 0,
                block_state: Some(NbtValue::Compound(vec![(
                    "name".into(),
                    NbtValue::String("minecraft:water".into()),
                )])),
                legacy_tile_id: None,
            },
        ];
        let encoded = encode_block_tick_queue(&ticks).unwrap().unwrap();
        assert_eq!(decode_block_tick_queue(&encoded).unwrap(), ticks);
    }

    #[test]
    fn adjusts_absolute_queue_time_by_saved_current_tick() {
        let root = NbtValue::Compound(vec![
            ("currentTick".into(), NbtValue::Int(100)),
            (
                "tickList".into(),
                NbtValue::List(vec![NbtValue::Compound(vec![
                    ("x".into(), NbtValue::Int(1)),
                    ("y".into(), NbtValue::Int(2)),
                    ("z".into(), NbtValue::Int(3)),
                    (
                        "blockState".into(),
                        NbtValue::Compound(vec![(
                            "name".into(),
                            NbtValue::String("minecraft:fire".into()),
                        )]),
                    ),
                    ("time".into(), NbtValue::Long(135)),
                ])]),
            ),
        ]);
        let encoded = nbt::encode_root("", &root).unwrap();
        assert_eq!(decode_block_tick_queue(&encoded).unwrap()[0].delay, 35);
    }

    #[test]
    fn preserves_legacy_tile_id_and_skips_unidentified_entries() {
        let ticks = vec![PendingBlockTick {
            x: 2,
            y: 3,
            z: 4,
            delay: 5,
            priority: 0,
            block_state: None,
            legacy_tile_id: Some(51),
        }];
        let encoded = encode_block_tick_queue(&ticks).unwrap().unwrap();
        assert_eq!(decode_block_tick_queue(&encoded).unwrap(), ticks);
        assert_eq!(encode_block_tick_queue(&[]).unwrap(), None);
    }

    #[test]
    fn falls_back_to_legacy_tile_id_when_modern_state_has_no_name() {
        let root = NbtValue::Compound(vec![
            ("currentTick".into(), NbtValue::Int(0)),
            (
                "tickList".into(),
                NbtValue::List(vec![NbtValue::Compound(vec![
                    ("x".into(), NbtValue::Int(4)),
                    ("y".into(), NbtValue::Int(5)),
                    ("z".into(), NbtValue::Int(6)),
                    ("blockState".into(), NbtValue::Compound(Vec::new())),
                    ("tileID".into(), NbtValue::Byte(51)),
                    ("time".into(), NbtValue::Long(7)),
                ])]),
            ),
        ]);
        let encoded = nbt::encode_root("", &root).unwrap();
        let ticks = decode_block_tick_queue(&encoded).unwrap();
        assert_eq!(ticks.len(), 1);
        assert!(ticks[0].block_state.is_none());
        assert_eq!(ticks[0].legacy_tile_id, Some(51));
        assert_eq!(ticks[0].delay, 7);
    }

    #[test]
    fn rejects_malformed_tick_queue_fields() {
        let root = NbtValue::Compound(vec![
            ("currentTick".into(), NbtValue::Int(0)),
            (
                "tickList".into(),
                NbtValue::List(vec![NbtValue::Compound(vec![(
                    "blockState".into(),
                    NbtValue::Compound(vec![(
                        "name".into(),
                        NbtValue::String("minecraft:fire".into()),
                    )]),
                )])]),
            ),
        ]);
        let encoded = nbt::encode_root("", &root).unwrap();
        assert_eq!(
            decode_block_tick_queue(&encoded),
            Err(BlockTickError::MissingField("time"))
        );
    }
}
