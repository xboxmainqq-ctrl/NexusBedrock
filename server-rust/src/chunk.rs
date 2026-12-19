//! Sparse chunk storage primitives inspired by Nukkit-MOT's ChunkManager.
//! Network palette serialization is deliberately kept in a separate module.

use std::collections::HashMap;

pub const CHUNK_WIDTH: i32 = 16;
pub const CHUNK_AREA: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct BlockState {
    pub runtime_id: u32,
    pub data: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LocalBlockPos {
    pub x: u8,
    pub y: i32,
    pub z: u8,
    pub layer: u8,
}

#[derive(Debug, Clone)]
pub struct Chunk {
    x: i32,
    z: i32,
    min_y: i32,
    max_y: i32,
    blocks: HashMap<LocalBlockPos, BlockState>,
}

impl Chunk {
    pub fn new(x: i32, z: i32, min_y: i32, max_y: i32) -> Self {
        Self {
            x,
            z,
            min_y,
            max_y,
            blocks: HashMap::new(),
        }
    }

    pub fn coordinates(&self) -> (i32, i32) {
        (self.x, self.z)
    }

    pub fn min_y(&self) -> i32 {
        self.min_y
    }

    pub fn max_y(&self) -> i32 {
        self.max_y
    }

    pub fn get_block(&self, pos: LocalBlockPos) -> BlockState {
        if !self.contains(pos) {
            return BlockState::default();
        }
        self.blocks.get(&pos).copied().unwrap_or_default()
    }

    pub fn set_block(&mut self, pos: LocalBlockPos, state: BlockState) -> bool {
        if !self.contains(pos) {
            return false;
        }
        if state == BlockState::default() {
            self.blocks.remove(&pos);
        } else {
            self.blocks.insert(pos, state);
        }
        true
    }

    pub fn non_air_block_count(&self) -> usize {
        self.blocks.len()
    }

    /// Iterates the non-air block states stored in this chunk.
    pub fn iter_blocks(&self) -> impl Iterator<Item = (LocalBlockPos, BlockState)> + '_ {
        self.blocks.iter().map(|(pos, state)| (*pos, *state))
    }

    /// Replaces all stored blocks atomically after validating every local position.
    ///
    /// Air entries are omitted from the sparse map, matching normal chunk writes.
    pub fn replace_blocks<I>(&mut self, blocks: I) -> bool
    where
        I: IntoIterator<Item = (LocalBlockPos, BlockState)>,
    {
        let mut replacement = HashMap::new();
        for (pos, state) in blocks {
            if !self.contains(pos) {
                return false;
            }
            if state != BlockState::default() {
                replacement.insert(pos, state);
            }
        }
        self.blocks = replacement;
        true
    }

    fn contains(&self, pos: LocalBlockPos) -> bool {
        i32::from(pos.x) < CHUNK_WIDTH
            && i32::from(pos.z) < CHUNK_WIDTH
            && (self.min_y..self.max_y).contains(&pos.y)
            && pos.layer <= 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_stores_and_removes_sparse_blocks() {
        let mut chunk = Chunk::new(-2, 4, -64, 320);
        let pos = LocalBlockPos {
            x: 15,
            y: 70,
            z: 0,
            layer: 0,
        };
        let stone = BlockState {
            runtime_id: 1,
            data: 0,
        };

        assert!(chunk.set_block(pos, stone));
        assert_eq!(chunk.get_block(pos), stone);
        assert_eq!(chunk.non_air_block_count(), 1);
        assert!(chunk.set_block(pos, BlockState::default()));
        assert_eq!(chunk.non_air_block_count(), 0);
    }

    #[test]
    fn replaces_all_blocks_atomically_and_omits_air() {
        let mut chunk = Chunk::new(0, 0, -64, 320);
        let first = LocalBlockPos {
            x: 1,
            y: 64,
            z: 2,
            layer: 0,
        };
        let second = LocalBlockPos {
            x: 3,
            y: 65,
            z: 4,
            layer: 1,
        };
        assert!(chunk.replace_blocks([
            (
                first,
                BlockState {
                    runtime_id: 7,
                    data: 0,
                },
            ),
            (second, BlockState::default()),
        ]));
        assert_eq!(chunk.get_block(first).runtime_id, 7);
        assert_eq!(chunk.non_air_block_count(), 1);

        let invalid = LocalBlockPos {
            x: 16,
            y: 64,
            z: 0,
            layer: 0,
        };
        assert!(!chunk.replace_blocks([(
            invalid,
            BlockState {
                runtime_id: 2,
                data: 0,
            },
        )]));
        assert_eq!(chunk.get_block(first).runtime_id, 7);
    }

    #[test]
    fn rejects_out_of_bounds_positions_and_invalid_layers() {
        let mut chunk = Chunk::new(0, 0, -64, 320);
        assert!(!chunk.set_block(
            LocalBlockPos {
                x: 16,
                y: 0,
                z: 0,
                layer: 0
            },
            BlockState {
                runtime_id: 1,
                data: 0
            }
        ));
        assert!(!chunk.set_block(
            LocalBlockPos {
                x: 0,
                y: 320,
                z: 0,
                layer: 0
            },
            BlockState {
                runtime_id: 1,
                data: 0
            }
        ));
        assert!(!chunk.set_block(
            LocalBlockPos {
                x: 0,
                y: 0,
                z: 0,
                layer: 2
            },
            BlockState {
                runtime_id: 1,
                data: 0
            }
        ));
    }
}
