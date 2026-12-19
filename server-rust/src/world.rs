//! World and chunk manager modeled after Nukkit-MOT Level/ChunkManager.

use crate::chunk::{BlockState, Chunk, LocalBlockPos, CHUNK_WIDTH};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

pub const DEFAULT_MIN_Y: i32 = -64;
pub const DEFAULT_MAX_Y: i32 = 320;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldConfig {
    pub name: String,
    pub seed: i64,
    pub min_y: i32,
    /// Exclusive upper Y bound.
    pub max_y: i32,
}

impl WorldConfig {
    pub fn new(name: impl Into<String>, seed: i64) -> Self {
        Self {
            name: name.into(),
            seed,
            min_y: DEFAULT_MIN_Y,
            max_y: DEFAULT_MAX_Y,
        }
    }

    pub fn validate(&self) -> Result<(), WorldError> {
        if self.name.trim().is_empty()
            || self.name.len() > 64
            || self.name.chars().any(char::is_control)
        {
            return Err(WorldError::InvalidName);
        }

        let height = self.max_y.checked_sub(self.min_y);
        if !matches!(height, Some(1..=1024))
            || self.min_y.rem_euclid(16) != 0
            || self.max_y.rem_euclid(16) != 0
        {
            return Err(WorldError::InvalidHeightRange);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorldError {
    InvalidName,
    InvalidHeightRange,
    DuplicateWorld,
    WorldNotFound,
    PoisonedLock,
}

#[derive(Debug)]
pub struct World {
    config: WorldConfig,
    chunks: RwLock<HashMap<(i32, i32), Arc<RwLock<Chunk>>>>,
}

impl World {
    pub fn new(config: WorldConfig) -> Result<Self, WorldError> {
        config.validate()?;
        Ok(Self {
            config,
            chunks: RwLock::new(HashMap::new()),
        })
    }

    pub fn name(&self) -> &str {
        &self.config.name
    }

    pub fn seed(&self) -> i64 {
        self.config.seed
    }

    pub fn min_y(&self) -> i32 {
        self.config.min_y
    }

    pub fn max_y(&self) -> i32 {
        self.config.max_y
    }

    /// Returns a loaded chunk without creating an empty one.
    pub fn get_chunk(
        &self,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Result<Option<Arc<RwLock<Chunk>>>, WorldError> {
        Ok(self
            .chunks
            .read()
            .map_err(|_| WorldError::PoisonedLock)?
            .get(&(chunk_x, chunk_z))
            .cloned())
    }

    pub fn get_or_create_chunk(
        &self,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Result<Arc<RwLock<Chunk>>, WorldError> {
        if let Some(chunk) = self.get_chunk(chunk_x, chunk_z)? {
            return Ok(chunk);
        }

        let mut chunks = self.chunks.write().map_err(|_| WorldError::PoisonedLock)?;
        Ok(Arc::clone(chunks.entry((chunk_x, chunk_z)).or_insert_with(
            || {
                Arc::new(RwLock::new(Chunk::new(
                    chunk_x,
                    chunk_z,
                    self.config.min_y,
                    self.config.max_y,
                )))
            },
        )))
    }

    pub fn chunk_count(&self) -> Result<usize, WorldError> {
        Ok(self
            .chunks
            .read()
            .map_err(|_| WorldError::PoisonedLock)?
            .len())
    }

    pub fn get_block(&self, x: i32, y: i32, z: i32, layer: u8) -> Result<BlockState, WorldError> {
        if !(self.config.min_y..self.config.max_y).contains(&y) || layer > 1 {
            return Ok(BlockState::default());
        }

        let chunk_x = x.div_euclid(CHUNK_WIDTH);
        let chunk_z = z.div_euclid(CHUNK_WIDTH);
        let Some(chunk) = self.get_chunk(chunk_x, chunk_z)? else {
            return Ok(BlockState::default());
        };
        let pos = LocalBlockPos {
            x: x.rem_euclid(CHUNK_WIDTH) as u8,
            y,
            z: z.rem_euclid(CHUNK_WIDTH) as u8,
            layer,
        };
        let state = chunk
            .read()
            .map_err(|_| WorldError::PoisonedLock)?
            .get_block(pos);
        Ok(state)
    }

    pub fn set_block(
        &self,
        x: i32,
        y: i32,
        z: i32,
        layer: u8,
        state: BlockState,
    ) -> Result<bool, WorldError> {
        if !(self.config.min_y..self.config.max_y).contains(&y) || layer > 1 {
            return Ok(false);
        }

        let chunk =
            self.get_or_create_chunk(x.div_euclid(CHUNK_WIDTH), z.div_euclid(CHUNK_WIDTH))?;
        let pos = LocalBlockPos {
            x: x.rem_euclid(CHUNK_WIDTH) as u8,
            y,
            z: z.rem_euclid(CHUNK_WIDTH) as u8,
            layer,
        };
        let changed = chunk
            .write()
            .map_err(|_| WorldError::PoisonedLock)?
            .set_block(pos, state);
        Ok(changed)
    }
}

#[derive(Debug, Default)]
pub struct WorldManager {
    worlds: RwLock<HashMap<String, Arc<World>>>,
}

impl WorldManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn create_world(&self, config: WorldConfig) -> Result<Arc<World>, WorldError> {
        config.validate()?;
        let mut worlds = self.worlds.write().map_err(|_| WorldError::PoisonedLock)?;
        if worlds.contains_key(&config.name) {
            return Err(WorldError::DuplicateWorld);
        }
        let name = config.name.clone();
        let world = Arc::new(World::new(config)?);
        worlds.insert(name, Arc::clone(&world));
        Ok(world)
    }

    pub fn get_world(&self, name: &str) -> Result<Option<Arc<World>>, WorldError> {
        Ok(self
            .worlds
            .read()
            .map_err(|_| WorldError::PoisonedLock)?
            .get(name)
            .cloned())
    }

    pub fn unload_world(&self, name: &str) -> Result<Arc<World>, WorldError> {
        self.worlds
            .write()
            .map_err(|_| WorldError::PoisonedLock)?
            .remove(name)
            .ok_or(WorldError::WorldNotFound)
    }

    pub fn world_count(&self) -> Result<usize, WorldError> {
        Ok(self
            .worlds
            .read()
            .map_err(|_| WorldError::PoisonedLock)?
            .len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manager_creates_and_unloads_named_worlds() {
        let manager = WorldManager::new();
        let world = manager.create_world(WorldConfig::new("world", 42)).unwrap();
        assert_eq!(world.seed(), 42);
        assert!(matches!(
            manager.create_world(WorldConfig::new("world", 1)),
            Err(WorldError::DuplicateWorld)
        ));
        assert_eq!(manager.world_count().unwrap(), 1);
        manager.unload_world("world").unwrap();
        assert_eq!(manager.world_count().unwrap(), 0);
    }

    #[test]
    fn world_maps_negative_coordinates_to_correct_chunk() {
        let world = World::new(WorldConfig::new("world", 9)).unwrap();
        let state = BlockState {
            runtime_id: 7,
            data: 2,
        };
        assert_eq!(
            world.get_block(-1, 64, -17, 0).unwrap(),
            BlockState::default()
        );
        assert_eq!(world.chunk_count().unwrap(), 0);
        assert!(world.set_block(-1, 64, -17, 0, state).unwrap());
        assert_eq!(world.get_block(-1, 64, -17, 0).unwrap(), state);
        assert_eq!(world.chunk_count().unwrap(), 1);
    }

    #[test]
    fn invalid_height_range_is_rejected_without_overflow() {
        let mut config = WorldConfig::new("world", 0);
        config.min_y = -63;
        assert_eq!(config.validate(), Err(WorldError::InvalidHeightRange));

        config.min_y = i32::MIN;
        config.max_y = i32::MAX;
        assert_eq!(config.validate(), Err(WorldError::InvalidHeightRange));
    }
}
