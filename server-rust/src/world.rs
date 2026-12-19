//! World and chunk manager modeled after Nukkit-MOT Level/ChunkManager.

use crate::chunk::{BlockState, Chunk, LocalBlockPos, CHUNK_WIDTH};
use crate::palette::PalettedStorage;
use crate::world_storage::ChunkColumnSnapshot;
use std::collections::BTreeMap;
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
    InvalidStoredChunk,
    Palette(String),
    Storage(String),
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

    /// Returns the coordinates of currently loaded chunk columns in stable order.
    pub fn loaded_chunk_coordinates(&self) -> Result<Vec<(i32, i32)>, WorldError> {
        let chunks = self.chunks.read().map_err(|_| WorldError::PoisonedLock)?;
        let mut coordinates: Vec<_> = chunks.keys().copied().collect();
        coordinates.sort_unstable();
        Ok(coordinates)
    }

    /// Removes a loaded chunk from the world's active cache without creating it.
    ///
    /// The returned shared chunk handle lets the caller finish persistence or other
    /// unload work before dropping the final reference.
    pub fn unload_chunk(
        &self,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Result<Option<Arc<RwLock<Chunk>>>, WorldError> {
        Ok(self
            .chunks
            .write()
            .map_err(|_| WorldError::PoisonedLock)?
            .remove(&(chunk_x, chunk_z)))
    }

    /// Restores the block layers from a decoded Nukkit-MOT persistence snapshot.
    ///
    /// Block palette runtime IDs are copied into the in-memory chunk; biome, height-map,
    /// block-entity and actor data remain on the snapshot for their respective systems.
    /// The existing block map is replaced only after the entire section payload validates.
    pub fn restore_chunk_column_blocks(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        snapshot: &ChunkColumnSnapshot,
    ) -> Result<(), WorldError> {
        let mut blocks = Vec::new();

        for (section_y, layers) in &snapshot.subchunks {
            let section_min_y = i32::from(*section_y) * 16;
            if layers.len() != 2
                || section_min_y < self.config.min_y
                || section_min_y + 16 > self.config.max_y
            {
                return Err(WorldError::InvalidStoredChunk);
            }
            for (layer_index, storage) in layers.iter().enumerate() {
                for index in 0..4096usize {
                    let runtime_id = storage
                        .get(index)
                        .map_err(|error| WorldError::Palette(format!("{error:?}")))?;
                    if runtime_id == 0 {
                        continue;
                    }

                    let local_x = ((index >> 8) & 0x0f) as u8;
                    let local_z = ((index >> 4) & 0x0f) as u8;
                    let local_y = (index & 0x0f) as i32;
                    let world_y = i32::from(*section_y) * 16 + local_y;
                    if !(self.config.min_y..self.config.max_y).contains(&world_y) {
                        return Err(WorldError::InvalidStoredChunk);
                    }

                    blocks.push((
                        LocalBlockPos {
                            x: local_x,
                            y: world_y,
                            z: local_z,
                            layer: layer_index as u8,
                        },
                        BlockState {
                            runtime_id,
                            data: 0,
                        },
                    ));
                }
            }
        }

        let chunk = self.get_or_create_chunk(chunk_x, chunk_z)?;
        let replaced = chunk
            .write()
            .map_err(|_| WorldError::PoisonedLock)?
            .replace_blocks(blocks);
        if !replaced {
            return Err(WorldError::InvalidStoredChunk);
        }
        Ok(())
    }

    /// Builds the persistent two-layer sub-chunk palettes for a loaded chunk.
    ///
    /// The palette index follows Nukkit-MOT's block storage order (x, z, y).
    /// Every section in the requested dimension range is emitted, including empty ones.
    pub fn snapshot_chunk_subchunks(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        min_section_y: i8,
        max_section_y: i8,
    ) -> Result<BTreeMap<i8, Vec<PalettedStorage>>, WorldError> {
        if min_section_y > max_section_y
            || i32::from(min_section_y) * 16 < self.config.min_y
            || (i32::from(max_section_y) + 1) * 16 > self.config.max_y
        {
            return Err(WorldError::InvalidStoredChunk);
        }

        let mut sections = BTreeMap::new();
        for section_y in min_section_y..=max_section_y {
            sections.insert(
                section_y,
                vec![PalettedStorage::new(0), PalettedStorage::new(0)],
            );
        }

        let Some(chunk) = self.get_chunk(chunk_x, chunk_z)? else {
            return Ok(sections);
        };
        let chunk = chunk.read().map_err(|_| WorldError::PoisonedLock)?;
        for (pos, state) in chunk.iter_blocks() {
            let section_y = pos.y.div_euclid(16) as i8;
            let local_y = pos.y.rem_euclid(16) as usize;
            let index = (usize::from(pos.x) << 8) | (usize::from(pos.z) << 4) | local_y;
            let layers = sections
                .get_mut(&section_y)
                .ok_or(WorldError::InvalidStoredChunk)?;
            let layer = layers
                .get_mut(usize::from(pos.layer))
                .ok_or(WorldError::InvalidStoredChunk)?;
            layer
                .set(index, state.runtime_id)
                .map_err(|error| WorldError::Palette(format!("{error:?}")))?;
        }
        Ok(sections)
    }

    /// Combines current in-memory block layers with the non-block data from a loaded column.
    ///
    /// Height maps, biome palettes, block entities, actors and chunk metadata are retained
    /// from the supplied snapshot; only the sub-chunk block palettes are refreshed.
    pub fn snapshot_chunk_column(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        min_section_y: i8,
        max_section_y: i8,
        base: &ChunkColumnSnapshot,
    ) -> Result<ChunkColumnSnapshot, WorldError> {
        let mut snapshot = base.clone();
        snapshot.subchunks =
            self.snapshot_chunk_subchunks(chunk_x, chunk_z, min_section_y, max_section_y)?;
        Ok(snapshot)
    }

    /// Loads a persisted Nukkit-MOT column and restores its block layers into this world.
    ///
    /// The decoded snapshot is also returned so callers can retain biome, height-map,
    /// block-entity and actor data for later game systems.
    pub fn load_chunk_column<F, L>(
        &self,
        database: &crate::bedrock_database::BedrockDatabase,
        chunk_x: i32,
        chunk_z: i32,
        dimension_id: i32,
        min_section_y: i8,
        max_section_y: i8,
        runtime_for_state: F,
        runtime_for_legacy: L,
    ) -> Result<Option<ChunkColumnSnapshot>, WorldError>
    where
        F: FnMut(usize, &crate::nbt::NbtValue) -> Option<u32>,
        L: FnMut(u16, u8) -> u32,
    {
        let snapshot = crate::world_storage::load_chunk_column_snapshot(
            database,
            chunk_x,
            chunk_z,
            dimension_id,
            min_section_y,
            max_section_y,
            runtime_for_state,
            runtime_for_legacy,
        )
        .map_err(|error| WorldError::Storage(error.to_string()))?;

        if let Some(snapshot) = &snapshot {
            self.restore_chunk_column_blocks(chunk_x, chunk_z, snapshot)?;
        }
        Ok(snapshot)
    }

    /// Saves the current in-memory block layers together with a column's other Nukkit data.
    pub fn save_chunk_column<F>(
        &self,
        database: &crate::bedrock_database::BedrockDatabase,
        chunk_x: i32,
        chunk_z: i32,
        dimension_id: i32,
        min_section_y: i8,
        max_section_y: i8,
        base: &ChunkColumnSnapshot,
        state_for_runtime: F,
        sync: bool,
    ) -> Result<(), WorldError>
    where
        F: FnMut(usize, u32) -> Option<crate::nbt::NbtValue>,
    {
        let snapshot =
            self.snapshot_chunk_column(chunk_x, chunk_z, min_section_y, max_section_y, base)?;
        crate::world_storage::save_chunk_column_snapshot(
            database,
            chunk_x,
            chunk_z,
            dimension_id,
            min_section_y,
            max_section_y,
            &snapshot,
            state_for_runtime,
            sync,
        )
        .map_err(|error| WorldError::Storage(error.to_string()))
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
    fn unloads_only_loaded_chunks_and_returns_the_chunk_handle() {
        let world = World::new(WorldConfig::new("world", 9)).unwrap();
        assert!(world.unload_chunk(4, -2).unwrap().is_none());

        world
            .set_block(
                65,
                70,
                -31,
                0,
                BlockState {
                    runtime_id: 12,
                    data: 0,
                },
            )
            .unwrap();
        assert_eq!(world.loaded_chunk_coordinates().unwrap(), vec![(4, -2)]);

        let unloaded = world.unload_chunk(4, -2).unwrap().unwrap();
        assert_eq!(
            unloaded
                .read()
                .unwrap()
                .get_block(LocalBlockPos {
                    x: 1,
                    y: 70,
                    z: 1,
                    layer: 0,
                })
                .runtime_id,
            12
        );
        assert_eq!(world.chunk_count().unwrap(), 0);
        assert!(world.get_chunk(4, -2).unwrap().is_none());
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
    fn restores_block_palettes_from_a_persisted_chunk_snapshot() {
        use crate::chunk_state::ChunkState;
        use crate::palette::PalettedStorage;

        let world = World::new(WorldConfig::new("world", 9)).unwrap();
        let mut base_layer = PalettedStorage::new(0);
        let mut overlay_layer = PalettedStorage::new(0);
        let base_index = (2usize << 8) | (3usize << 4) | 7usize;
        let overlay_index = (4usize << 8) | (5usize << 4) | 8usize;
        base_layer.set(base_index, 7).unwrap();
        overlay_layer.set(overlay_index, 9).unwrap();

        let mut subchunks = std::collections::BTreeMap::new();
        subchunks.insert(-4, vec![base_layer, overlay_layer]);
        let snapshot = ChunkColumnSnapshot {
            header: crate::world_storage::ChunkColumnHeader {
                version: 42,
                state: ChunkState::Finished,
            },
            needs_rewrite: false,
            subchunks,
            height_map: [0; 256],
            biomes_2d: None,
            biomes_3d: None,
            block_entities: Vec::new(),
            actor_records: None,
            legacy_entities: Vec::new(),
            pending_ticks: None,
        };

        world.restore_chunk_column_blocks(-1, 3, &snapshot).unwrap();
        assert_eq!(
            world.get_block(-14, -57, 51, 0).unwrap(),
            BlockState {
                runtime_id: 7,
                data: 0,
            }
        );
        assert_eq!(
            world.get_block(-12, -56, 53, 1).unwrap(),
            BlockState {
                runtime_id: 9,
                data: 0,
            }
        );
        assert_eq!(world.chunk_count().unwrap(), 1);
    }

    #[test]
    fn saves_and_loads_world_blocks_through_bedrock_column_storage() {
        use crate::chunk_state::ChunkState;
        use crate::world_storage::ChunkColumnHeader;

        let directory = tempfile::tempdir().unwrap();
        let database =
            crate::bedrock_database::BedrockDatabase::open_world(directory.path()).unwrap();
        let world = World::new(WorldConfig::new("world", 9)).unwrap();
        let block = BlockState {
            runtime_id: 17,
            data: 0,
        };
        world.set_block(-1, 64, 15, 0, block).unwrap();

        let base = ChunkColumnSnapshot {
            header: ChunkColumnHeader {
                version: crate::chunk_state::CURRENT_LEVEL_CHUNK_VERSION,
                state: ChunkState::Finished,
            },
            needs_rewrite: false,
            subchunks: BTreeMap::new(),
            height_map: [71; 256],
            biomes_2d: Some([4; 256]),
            biomes_3d: None,
            block_entities: Vec::new(),
            actor_records: None,
            legacy_entities: Vec::new(),
            pending_ticks: None,
        };

        world
            .save_chunk_column(
                &database,
                -1,
                0,
                0,
                -4,
                19,
                &base,
                |_, runtime_id| {
                    Some(crate::nbt::NbtValue::Compound(vec![(
                        "runtime".into(),
                        crate::nbt::NbtValue::Int(runtime_id as i32),
                    )]))
                },
                true,
            )
            .unwrap();

        let loaded_world = World::new(WorldConfig::new("loaded", 9)).unwrap();
        let loaded = loaded_world
            .load_chunk_column(
                &database,
                -1,
                0,
                0,
                -4,
                19,
                |_, state| match state {
                    crate::nbt::NbtValue::Compound(fields) => {
                        fields.iter().find_map(|(name, value)| {
                            if name == "runtime" {
                                if let crate::nbt::NbtValue::Int(runtime_id) = value {
                                    return u32::try_from(*runtime_id).ok();
                                }
                            }
                            None
                        })
                    }
                    _ => None,
                },
                |_, _| 0,
            )
            .unwrap()
            .unwrap();

        assert_eq!(loaded_world.get_block(-1, 64, 15, 0).unwrap(), block);
        assert_eq!(loaded.height_map, [71; 256]);
        assert_eq!(loaded.biomes_2d, Some([4; 256]));
    }

    #[test]
    fn rejects_invalid_empty_section_before_replacing_existing_blocks() {
        use crate::chunk_state::ChunkState;

        let world = World::new(WorldConfig::new("world", 9)).unwrap();
        let existing = BlockState {
            runtime_id: 3,
            data: 0,
        };
        world.set_block(0, 64, 0, 0, existing).unwrap();

        let mut subchunks = std::collections::BTreeMap::new();
        subchunks.insert(20, vec![PalettedStorage::new(0), PalettedStorage::new(0)]);
        let snapshot = ChunkColumnSnapshot {
            header: crate::world_storage::ChunkColumnHeader {
                version: 42,
                state: ChunkState::Finished,
            },
            needs_rewrite: false,
            subchunks,
            height_map: [0; 256],
            biomes_2d: None,
            biomes_3d: None,
            block_entities: Vec::new(),
            actor_records: None,
            legacy_entities: Vec::new(),
            pending_ticks: None,
        };

        assert_eq!(
            world.restore_chunk_column_blocks(0, 0, &snapshot),
            Err(WorldError::InvalidStoredChunk)
        );
        assert_eq!(world.get_block(0, 64, 0, 0).unwrap(), existing);
    }

    #[test]
    fn chunk_snapshot_refreshes_blocks_and_preserves_non_block_data() {
        use crate::chunk_state::ChunkState;

        let world = World::new(WorldConfig::new("world", 9)).unwrap();
        world
            .set_block(
                1,
                64,
                2,
                0,
                BlockState {
                    runtime_id: 17,
                    data: 0,
                },
            )
            .unwrap();
        let mut base = ChunkColumnSnapshot {
            header: crate::world_storage::ChunkColumnHeader {
                version: 42,
                state: ChunkState::Populated,
            },
            needs_rewrite: false,
            subchunks: BTreeMap::new(),
            height_map: [23; 256],
            biomes_2d: Some([4; 256]),
            biomes_3d: None,
            block_entities: vec![crate::nbt::NbtValue::Compound(vec![(
                "id".into(),
                crate::nbt::NbtValue::String("Chest".into()),
            )])],
            actor_records: None,
            legacy_entities: Vec::new(),
            pending_ticks: None,
        };
        base.subchunks.insert(0, vec![PalettedStorage::new(99)]);

        let snapshot = world.snapshot_chunk_column(0, 0, -4, 19, &base).unwrap();

        assert_eq!(
            snapshot.subchunks[&4][0].get((1 << 8) | (2 << 4)).unwrap(),
            17
        );
        assert_eq!(snapshot.subchunks[&4][1].get(0).unwrap(), 0);
        assert_eq!(snapshot.height_map, [23; 256]);
        assert_eq!(snapshot.biomes_2d, Some([4; 256]));
        assert_eq!(snapshot.block_entities, base.block_entities);
        assert_eq!(snapshot.header, base.header);
    }

    #[test]
    fn refuses_out_of_world_snapshot_without_replacing_existing_blocks() {
        use crate::chunk_state::ChunkState;
        use crate::palette::PalettedStorage;

        let world = World::new(WorldConfig::new("world", 9)).unwrap();
        let existing = BlockState {
            runtime_id: 3,
            data: 0,
        };
        world.set_block(0, 64, 0, 0, existing).unwrap();

        let mut layer = PalettedStorage::new(0);
        layer.set(0, 5).unwrap();
        let mut subchunks = std::collections::BTreeMap::new();
        subchunks.insert(20, vec![layer, PalettedStorage::new(0)]);
        let snapshot = ChunkColumnSnapshot {
            header: crate::world_storage::ChunkColumnHeader {
                version: 42,
                state: ChunkState::Finished,
            },
            needs_rewrite: false,
            subchunks,
            height_map: [0; 256],
            biomes_2d: None,
            biomes_3d: None,
            block_entities: Vec::new(),
            actor_records: None,
            legacy_entities: Vec::new(),
            pending_ticks: None,
        };

        assert_eq!(
            world.restore_chunk_column_blocks(0, 0, &snapshot),
            Err(WorldError::InvalidStoredChunk)
        );
        assert_eq!(world.get_block(0, 64, 0, 0).unwrap(), existing);
    }

    #[test]
    fn snapshots_loaded_chunk_blocks_into_nukkit_subchunk_palettes() {
        let world = World::new(WorldConfig::new("world", 9)).unwrap();
        world
            .set_block(
                2,
                -57,
                3,
                0,
                BlockState {
                    runtime_id: 7,
                    data: 0,
                },
            )
            .unwrap();
        world
            .set_block(
                4,
                -56,
                5,
                1,
                BlockState {
                    runtime_id: 9,
                    data: 0,
                },
            )
            .unwrap();
        let sections = world.snapshot_chunk_subchunks(0, 0, -4, -3).unwrap();
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[&-4][0].get((2 << 8) | (3 << 4) | 7).unwrap(), 7);
        assert_eq!(sections[&-4][1].get((4 << 8) | (5 << 4) | 8).unwrap(), 9);
        assert_eq!(sections[&-3][0].get(0).unwrap(), 0);
    }

    #[test]
    fn snapshot_rejects_sections_outside_world_height() {
        let world = World::new(WorldConfig::new("world", 9)).unwrap();
        assert_eq!(
            world.snapshot_chunk_subchunks(0, 0, -5, -4),
            Err(WorldError::InvalidStoredChunk)
        );
    }

    #[test]
    fn snapshot_of_unloaded_chunk_contains_requested_empty_sections() {
        let world = World::new(WorldConfig::new("world", 9)).unwrap();
        let sections = world.snapshot_chunk_subchunks(-3, 7, -4, -2).unwrap();

        assert_eq!(sections.len(), 3);
        assert!(sections.contains_key(&-4));
        assert!(sections.contains_key(&-3));
        assert!(sections.contains_key(&-2));
        for layers in sections.values() {
            assert_eq!(layers.len(), 2);
            assert_eq!(layers[0].get(0).unwrap(), 0);
            assert_eq!(layers[1].get(4095).unwrap(), 0);
        }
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
