//! Connects the Bedrock sub-chunk codec to native LevelDB keys and values.

use crate::bedrock_database::{BedrockDatabase, StorageError};
use crate::block_ticks::{
    decode_block_tick_queue, encode_block_tick_queue, BlockTickError, PendingBlockTick,
};
use crate::chunk_state::{
    deserialize_finalization_state, serialize_finalization_state, ChunkState, ChunkStateError,
    CURRENT_LEVEL_CHUNK_VERSION, CURRENT_LEVEL_LEGACY_CHUNK_VERSION,
};
use crate::leveldb::{
    actor_digest_key, actor_record_key, actor_storage_key, chunk_key, dimension_chunk_key,
    dimension_sub_chunk_key, sub_chunk_key, BedrockKeyType,
};
use crate::nbt::NbtValue;
use crate::palette::PalettedStorage;
use crate::subchunk::{
    decode_subchunk_compatible, decode_subchunk_v9, decode_subchunk_v9_header, encode_subchunk_v9,
    SubChunkError,
};
use bedrock_leveldb::WriteBatch;
use bytes::Bytes;
use std::collections::{BTreeMap, HashSet};

#[derive(Debug)]
pub enum WorldStorageError {
    InvalidData2dLength(usize),
    InvalidData3dLength(usize),
    InvalidBlockExtraDataLength(usize),
    UnsupportedChunkVersion(u8),
    InvalidSectionRange { min: i8, max: i8 },
    SectionOutsideDimension(i8),
    InvalidBiomeSectionCount { expected: usize, actual: usize },
    Database(StorageError),
    SubChunk(SubChunkError),
    ChunkState(ChunkStateError),
    Nbt(String),
    BlockTicks(BlockTickError),
    Palette(String),
}

impl std::fmt::Display for WorldStorageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(formatter, "world database error: {error}"),
            Self::InvalidData2dLength(length) => {
                write!(formatter, "invalid DATA_2D length: {length}")
            }
            Self::InvalidData3dLength(length) => {
                write!(formatter, "invalid DATA_3D length: {length}")
            }
            Self::InvalidBlockExtraDataLength(length) => {
                write!(formatter, "invalid BLOCK_EXTRA_DATA length: {length}")
            }
            Self::UnsupportedChunkVersion(version) => {
                write!(formatter, "unsupported Nukkit chunk version: {version}")
            }
            Self::InvalidSectionRange { min, max } => {
                write!(formatter, "invalid sub-chunk section range: {min}..={max}")
            }
            Self::SectionOutsideDimension(section_y) => {
                write!(
                    formatter,
                    "sub-chunk section {section_y} is outside the dimension"
                )
            }
            Self::InvalidBiomeSectionCount { expected, actual } => {
                write!(
                    formatter,
                    "expected {expected} biome sections, got {actual}"
                )
            }
            Self::SubChunk(error) => write!(formatter, "sub-chunk error: {error}"),
            Self::ChunkState(error) => write!(formatter, "chunk state error: {error}"),
            Self::Nbt(error) => write!(formatter, "block entity NBT error: {error}"),
            Self::BlockTicks(error) => write!(formatter, "block tick queue error: {error}"),
            Self::Palette(error) => write!(formatter, "biome palette error: {error}"),
        }
    }
}

impl std::error::Error for WorldStorageError {}

impl From<StorageError> for WorldStorageError {
    fn from(error: StorageError) -> Self {
        Self::Database(error)
    }
}

impl From<SubChunkError> for WorldStorageError {
    fn from(error: SubChunkError) -> Self {
        Self::SubChunk(error)
    }
}

impl From<ChunkStateError> for WorldStorageError {
    fn from(error: ChunkStateError) -> Self {
        Self::ChunkState(error)
    }
}

/// Writes Nukkit-MOT chunk version markers and finalization state atomically.
pub fn save_chunk_metadata(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    state: ChunkState,
    sync: bool,
) -> Result<(), WorldStorageError> {
    let finalization = serialize_finalization_state(state)?;
    let (version_key, legacy_key, state_key) = if dimension_id == 0 {
        (
            chunk_key(chunk_x, chunk_z, BedrockKeyType::Version).to_vec(),
            chunk_key(chunk_x, chunk_z, BedrockKeyType::VersionOld).to_vec(),
            chunk_key(chunk_x, chunk_z, BedrockKeyType::StateFinalization).to_vec(),
        )
    } else {
        (
            dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::Version).to_vec(),
            dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::VersionOld)
                .to_vec(),
            dimension_chunk_key(
                chunk_x,
                chunk_z,
                dimension_id,
                BedrockKeyType::StateFinalization,
            )
            .to_vec(),
        )
    };

    let mut batch = WriteBatch::new();
    batch.put(
        Bytes::from(version_key),
        Bytes::from_static(&[CURRENT_LEVEL_CHUNK_VERSION]),
    );
    batch.put(
        Bytes::from(legacy_key),
        Bytes::from_static(&[CURRENT_LEVEL_LEGACY_CHUNK_VERSION]),
    );
    batch.put(
        Bytes::from(state_key),
        Bytes::copy_from_slice(&finalization),
    );
    database.write_batch(batch, sync)?;
    Ok(())
}

/// Missing finalization keys default to FINISHED, matching Nukkit-MOT.
pub fn load_chunk_state(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
) -> Result<ChunkState, WorldStorageError> {
    let key = if dimension_id == 0 {
        chunk_key(chunk_x, chunk_z, BedrockKeyType::StateFinalization).to_vec()
    } else {
        dimension_chunk_key(
            chunk_x,
            chunk_z,
            dimension_id,
            BedrockKeyType::StateFinalization,
        )
        .to_vec()
    };
    let value = database.get(&key)?;
    Ok(deserialize_finalization_state(value.as_deref())?)
}

/// Reads the modern chunk version, falling back to the legacy key as Nukkit does.
pub fn load_chunk_version(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
) -> Result<Option<u8>, WorldStorageError> {
    let (version_key, legacy_key) = if dimension_id == 0 {
        (
            chunk_key(chunk_x, chunk_z, BedrockKeyType::Version).to_vec(),
            chunk_key(chunk_x, chunk_z, BedrockKeyType::VersionOld).to_vec(),
        )
    } else {
        (
            dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::Version).to_vec(),
            dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::VersionOld)
                .to_vec(),
        )
    };
    for key in [version_key, legacy_key] {
        if let Some(value) = database.get(&key)? {
            if value.len() == 1 {
                return Ok(Some(value[0]));
            }
        }
    }
    Ok(None)
}

/// Tests whether a chunk column exists using Nukkit-MOT's version-key rule.
pub fn chunk_exists(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
) -> Result<bool, WorldStorageError> {
    Ok(load_chunk_version(database, chunk_x, chunk_z, dimension_id)?.is_some())
}

/// The small metadata header needed before decoding a complete Nukkit chunk column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkColumnHeader {
    pub version: u8,
    pub state: ChunkState,
}

/// Raw, fully assembled persistence snapshot for one Nukkit-MOT chunk column.
///
/// The 3D biome representation takes precedence over DATA_2D, matching the
/// provider load order. Entity actor records and legacy entity tags are kept
/// separately so a later entity decoder can apply Nukkit-MOT's fallback rules.
#[derive(Debug, Clone)]
pub struct ChunkColumnSnapshot {
    pub header: ChunkColumnHeader,
    pub needs_rewrite: bool,
    pub subchunks: BTreeMap<i8, Vec<PalettedStorage>>,
    pub height_map: [u16; 256],
    pub biomes_2d: Option<[u8; 256]>,
    pub biomes_3d: Option<Vec<PalettedStorage>>,
    pub block_entities: Vec<NbtValue>,
    pub actor_records: Option<Vec<ActorRecord>>,
    pub legacy_entities: Vec<NbtValue>,
    pub pending_ticks: Option<Vec<PendingBlockTick>>,
}

/// Loads version and finalization state together; absent version means no chunk column.
pub fn load_chunk_column_header(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
) -> Result<Option<ChunkColumnHeader>, WorldStorageError> {
    let Some(version) = load_chunk_version(database, chunk_x, chunk_z, dimension_id)? else {
        return Ok(None);
    };
    let state = load_chunk_state(database, chunk_x, chunk_z, dimension_id)?;
    Ok(Some(ChunkColumnHeader { version, state }))
}

/// Reads Nukkit-MOT's legacy extra-block records: count, then (packed position, full block ID).
fn load_block_extra_data(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
) -> Result<BTreeMap<i32, u16>, WorldStorageError> {
    let key = if dimension_id == 0 {
        chunk_key(chunk_x, chunk_z, BedrockKeyType::BlockExtraData).to_vec()
    } else {
        dimension_chunk_key(
            chunk_x,
            chunk_z,
            dimension_id,
            BedrockKeyType::BlockExtraData,
        )
        .to_vec()
    };
    let Some(value) = database.get(&key)? else {
        return Ok(BTreeMap::new());
    };
    if value.len() < 4 {
        return Err(WorldStorageError::InvalidBlockExtraDataLength(value.len()));
    }

    let count = i32::from_le_bytes(value[..4].try_into().expect("four-byte count"));
    let record_count = usize::try_from(count.max(0)).unwrap_or(0);
    let required = 4usize
        .checked_add(
            record_count
                .checked_mul(6)
                .ok_or(WorldStorageError::InvalidBlockExtraDataLength(value.len()))?,
        )
        .ok_or(WorldStorageError::InvalidBlockExtraDataLength(value.len()))?;
    if value.len() < required {
        return Err(WorldStorageError::InvalidBlockExtraDataLength(value.len()));
    }

    let mut records = BTreeMap::new();
    for index in 0..record_count {
        let offset = 4 + index * 6;
        let position = i32::from_le_bytes(value[offset..offset + 4].try_into().unwrap());
        let full_block = u16::from_le_bytes([value[offset + 4], value[offset + 5]]);
        records.insert(position, full_block);
    }
    Ok(records)
}

fn apply_block_extra_data<F>(
    chunk_version: u8,
    section_y: i8,
    layers: &mut [PalettedStorage],
    records: &BTreeMap<i32, u16>,
    runtime_for_legacy: &mut F,
) -> Result<(), WorldStorageError>
where
    F: FnMut(u16, u8) -> u32,
{
    if records.is_empty() {
        return Ok(());
    }
    let Some(second_layer) = layers.get_mut(1) else {
        return Ok(());
    };

    for (&packed_position, &full_block) in records {
        // Nukkit-MOT changed the legacy key layout at chunk version 3.
        let (x, y, z) = if chunk_version >= 3 {
            (
                ((packed_position >> 12) & 0x0f) as usize,
                (packed_position & 0xff) as usize,
                ((packed_position >> 8) & 0x0f) as usize,
            )
        } else {
            (
                ((packed_position >> 11) & 0x0f) as usize,
                (packed_position & 0x7f) as usize,
                ((packed_position >> 7) & 0x0f) as usize,
            )
        };
        if (y >> 4) as i8 != section_y {
            continue;
        }

        let block_id = full_block & 0x00ff;
        let block_data = ((full_block >> 8) & 0x000f) as u8;
        let runtime_id = runtime_for_legacy(block_id, block_data);
        let storage_index = (x << 8) | (z << 4) | (y & 0x0f);
        second_layer
            .set(storage_index, runtime_id)
            .map_err(|error| WorldStorageError::Palette(format!("{error:?}")))?;
    }
    Ok(())
}

/// Loads a complete persisted column in the same broad order as Nukkit-MOT's readChunk.
///
/// Section bounds are inclusive section-Y coordinates from the active dimension.
/// The caller supplies block-state mappings because the persisted palettes contain
/// vanilla state NBT, while old sub-chunks contain numeric legacy block IDs.
pub fn load_chunk_column_snapshot<F, L>(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    min_section_y: i8,
    max_section_y: i8,
    mut runtime_for_state: F,
    mut runtime_for_legacy: L,
) -> Result<Option<ChunkColumnSnapshot>, WorldStorageError>
where
    F: FnMut(usize, &NbtValue) -> Option<u32>,
    L: FnMut(u16, u8) -> u32,
{
    if min_section_y > max_section_y {
        return Err(WorldStorageError::InvalidSectionRange {
            min: min_section_y,
            max: max_section_y,
        });
    }

    let Some(header) = load_chunk_column_header(database, chunk_x, chunk_z, dimension_id)? else {
        return Ok(None);
    };
    if header.version > CURRENT_LEVEL_CHUNK_VERSION {
        return Err(WorldStorageError::UnsupportedChunkVersion(header.version));
    }

    let section_count = (i16::from(max_section_y) - i16::from(min_section_y) + 1) as usize;
    let extra_blocks = load_block_extra_data(database, chunk_x, chunk_z, dimension_id)?;
    let mut subchunks = BTreeMap::new();
    for section_y in min_section_y..=max_section_y {
        if let Some((_, layers)) = load_subchunk_compatible(
            database,
            chunk_x,
            chunk_z,
            dimension_id,
            section_y,
            |layer, state| runtime_for_state(layer, state),
            |block_id, metadata| runtime_for_legacy(block_id, metadata),
        )? {
            // Nukkit-MOT associates the decoded section with the key's Y coordinate;
            // the Y byte in the version-9 envelope is not used by its chunk loader.
            let mut layers = layers;
            apply_block_extra_data(
                header.version,
                section_y,
                &mut layers,
                &extra_blocks,
                &mut runtime_for_legacy,
            )?;
            subchunks.insert(section_y, layers);
        }
    }

    let data3d = load_chunk_data3d(database, chunk_x, chunk_z, dimension_id, section_count)?;
    let (height_map, biomes_2d, biomes_3d) = match data3d {
        Some((height_map, biomes_3d)) => (height_map, None, Some(biomes_3d)),
        None => {
            let (height_map, biomes_2d) =
                load_chunk_data2d(database, chunk_x, chunk_z, dimension_id)?
                    .unwrap_or(([0; 256], [0; 256]));
            (height_map, Some(biomes_2d), None)
        }
    };

    let block_entities = load_block_entities(database, chunk_x, chunk_z, dimension_id)?;
    let actor_records = load_actor_records(database, chunk_x, chunk_z, dimension_id)?;
    let legacy_entities = load_legacy_entities(database, chunk_x, chunk_z, dimension_id)?;
    let pending_ticks_key = if dimension_id == 0 {
        chunk_key(chunk_x, chunk_z, BedrockKeyType::PendingTicks).to_vec()
    } else {
        dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::PendingTicks).to_vec()
    };
    let pending_ticks = match database.get(&pending_ticks_key)? {
        Some(value) if !value.is_empty() => {
            Some(decode_block_tick_queue(&value).map_err(WorldStorageError::BlockTicks)?)
        }
        _ => None,
    };

    Ok(Some(ChunkColumnSnapshot {
        header,
        needs_rewrite: header.version < 7,
        subchunks,
        height_map,
        biomes_2d,
        biomes_3d,
        block_entities,
        actor_records,
        legacy_entities,
        pending_ticks,
    }))
}

const FINALIZATION_STATE_ENCODING_KEY: &[u8] = b"NukkitMOTFinalizationStateEncoding";
const FINALIZATION_STATE_ENCODING_BEDROCK: &[u8] = &[1];

/// Writes a decoded chunk-column snapshot in a single LevelDB batch.
/// Missing sub-chunks in the dimension range are deleted to prevent stale sections reappearing.
pub fn save_chunk_column_snapshot<F>(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    min_section_y: i8,
    max_section_y: i8,
    snapshot: &ChunkColumnSnapshot,
    mut state_for_runtime: F,
    sync: bool,
) -> Result<(), WorldStorageError>
where
    F: FnMut(usize, u32) -> Option<NbtValue>,
{
    if min_section_y > max_section_y {
        return Err(WorldStorageError::InvalidSectionRange {
            min: min_section_y,
            max: max_section_y,
        });
    }

    let section_count = (i16::from(max_section_y) - i16::from(min_section_y) + 1) as usize;
    if let Some(biomes_3d) = &snapshot.biomes_3d {
        if biomes_3d.len() != section_count {
            return Err(WorldStorageError::InvalidBiomeSectionCount {
                expected: section_count,
                actual: biomes_3d.len(),
            });
        }
    }
    if let Some(section_y) = snapshot
        .subchunks
        .keys()
        .find(|section_y| **section_y < min_section_y || **section_y > max_section_y)
    {
        return Err(WorldStorageError::SectionOutsideDimension(*section_y));
    }

    let finalization = serialize_finalization_state(snapshot.header.state)?;
    let (
        version_key,
        legacy_version_key,
        state_key,
        data_2d_key,
        data_3d_key,
        block_entities_key,
        legacy_entities_key,
        block_extra_data_key,
    ) = if dimension_id == 0 {
        (
            chunk_key(chunk_x, chunk_z, BedrockKeyType::Version).to_vec(),
            chunk_key(chunk_x, chunk_z, BedrockKeyType::VersionOld).to_vec(),
            chunk_key(chunk_x, chunk_z, BedrockKeyType::StateFinalization).to_vec(),
            chunk_key(chunk_x, chunk_z, BedrockKeyType::Data2d).to_vec(),
            chunk_key(chunk_x, chunk_z, BedrockKeyType::Data3d).to_vec(),
            chunk_key(chunk_x, chunk_z, BedrockKeyType::BlockEntities).to_vec(),
            chunk_key(chunk_x, chunk_z, BedrockKeyType::Entities).to_vec(),
            chunk_key(chunk_x, chunk_z, BedrockKeyType::BlockExtraData).to_vec(),
        )
    } else {
        (
            dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::Version).to_vec(),
            dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::VersionOld)
                .to_vec(),
            dimension_chunk_key(
                chunk_x,
                chunk_z,
                dimension_id,
                BedrockKeyType::StateFinalization,
            )
            .to_vec(),
            dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::Data2d).to_vec(),
            dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::Data3d).to_vec(),
            dimension_chunk_key(
                chunk_x,
                chunk_z,
                dimension_id,
                BedrockKeyType::BlockEntities,
            )
            .to_vec(),
            dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::Entities).to_vec(),
            dimension_chunk_key(
                chunk_x,
                chunk_z,
                dimension_id,
                BedrockKeyType::BlockExtraData,
            )
            .to_vec(),
        )
    };
    let pending_ticks_key = if dimension_id == 0 {
        chunk_key(chunk_x, chunk_z, BedrockKeyType::PendingTicks).to_vec()
    } else {
        dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::PendingTicks).to_vec()
    };
    let mut batch = WriteBatch::new();
    // Extra-block records have now been folded into the second sub-chunk layer.
    batch.delete(Bytes::from(block_extra_data_key));
    for section_y in min_section_y..=max_section_y {
        let key = if dimension_id == 0 {
            sub_chunk_key(chunk_x, chunk_z, section_y).to_vec()
        } else {
            dimension_sub_chunk_key(chunk_x, chunk_z, dimension_id, section_y).to_vec()
        };
        if let Some(layers) = snapshot.subchunks.get(&section_y) {
            let value = encode_subchunk_v9(section_y, layers, |layer, runtime_id| {
                state_for_runtime(layer, runtime_id)
            })?;
            batch.put(Bytes::from(key), Bytes::from(value));
        } else {
            batch.delete(Bytes::from(key));
        }
    }

    if let Some(biomes_3d) = &snapshot.biomes_3d {
        let mut value = Vec::new();
        for height in &snapshot.height_map {
            value.extend_from_slice(&height.to_le_bytes());
        }
        let mut previous: Option<&PalettedStorage> = None;
        for storage in biomes_3d {
            if previous.is_some_and(|last| last == storage) {
                value.push(DATA_3D_COPY_LAST_MARKER);
            } else {
                value.extend_from_slice(&crate::palette::encode_runtime_storage(storage));
            }
            previous = Some(storage);
        }
        batch.put(Bytes::from(data_3d_key), Bytes::from(value));
        batch.delete(Bytes::from(data_2d_key));
    } else {
        let mut value = Vec::with_capacity(768);
        for height in &snapshot.height_map {
            value.extend_from_slice(&height.to_le_bytes());
        }
        if let Some(biomes_2d) = &snapshot.biomes_2d {
            value.extend_from_slice(biomes_2d);
        } else {
            value.extend_from_slice(&[0; 256]);
        }
        batch.put(Bytes::from(data_2d_key), Bytes::from(value));
        batch.delete(Bytes::from(data_3d_key));
    }

    match encode_block_tick_queue(snapshot.pending_ticks.as_deref().unwrap_or(&[]))
        .map_err(WorldStorageError::BlockTicks)?
    {
        Some(value) => batch.put(Bytes::from(pending_ticks_key), Bytes::from(value)),
        None => batch.delete(Bytes::from(pending_ticks_key)),
    }

    if snapshot.block_entities.is_empty() {
        batch.delete(Bytes::from(block_entities_key));
    } else {
        let mut value = Vec::new();
        for entity in &snapshot.block_entities {
            let encoded = crate::nbt::encode_root("", entity)
                .map_err(|error| WorldStorageError::Nbt(format!("{error:?}")))?;
            value.extend_from_slice(&encoded);
        }
        batch.put(Bytes::from(block_entities_key), Bytes::from(value));
    }

    if let Some(records) = &snapshot.actor_records {
        let digest_key = actor_digest_key(chunk_x, chunk_z, dimension_id);
        let old_digest = database.get(&digest_key)?;
        let mut retained = HashSet::with_capacity(records.len());
        let mut digest = Vec::with_capacity(records.len() * 8);
        for record in records {
            if !retained.insert(record.storage_key) {
                continue;
            }
            digest.extend_from_slice(&record.storage_key);
            batch.put(
                Bytes::from(actor_record_key(&record.storage_key)),
                Bytes::copy_from_slice(&record.raw_nbt),
            );
        }
        if digest.is_empty() {
            batch.delete(Bytes::from(digest_key));
        } else {
            batch.put(Bytes::from(digest_key), Bytes::from(digest));
        }
        if let Some(old_digest) = old_digest {
            for old_key in old_digest.chunks_exact(8) {
                let storage_key: [u8; 8] = old_key.try_into().expect("eight-byte actor key");
                if !retained.contains(&storage_key) {
                    batch.delete(Bytes::from(actor_record_key(&storage_key)));
                }
            }
        }
        batch.delete(Bytes::from(legacy_entities_key));
    } else {
        let digest_key = actor_digest_key(chunk_x, chunk_z, dimension_id);
        if let Some(old_digest) = database.get(&digest_key)? {
            for old_key in old_digest.chunks_exact(8) {
                let storage_key: [u8; 8] = old_key.try_into().expect("eight-byte actor key");
                batch.delete(Bytes::from(actor_record_key(&storage_key)));
            }
        }
        batch.delete(Bytes::from(digest_key));

        if snapshot.legacy_entities.is_empty() {
            batch.delete(Bytes::from(legacy_entities_key));
        } else {
            let mut value = Vec::new();
            for entity in &snapshot.legacy_entities {
                let encoded = crate::nbt::encode_root("", entity)
                    .map_err(|error| WorldStorageError::Nbt(format!("{error:?}")))?;
                value.extend_from_slice(&encoded);
            }
            batch.put(Bytes::from(legacy_entities_key), Bytes::from(value));
        }
    }

    batch.put(
        Bytes::from(version_key),
        Bytes::from_static(&[CURRENT_LEVEL_CHUNK_VERSION]),
    );
    batch.put(
        Bytes::from(legacy_version_key),
        Bytes::from_static(&[CURRENT_LEVEL_LEGACY_CHUNK_VERSION]),
    );
    batch.put(
        Bytes::from(state_key),
        Bytes::copy_from_slice(&finalization),
    );
    batch.put(
        Bytes::from_static(FINALIZATION_STATE_ENCODING_KEY),
        Bytes::from_static(FINALIZATION_STATE_ENCODING_BEDROCK),
    );

    database.write_batch(batch, sync)?;
    Ok(())
}
/// Persists Nukkit-MOT's legacy 2D height map and biome column (256 LE u16 heights + 256 biome bytes).
pub fn save_chunk_data2d(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    height_map: &[u16; 256],
    biome_ids: &[u8; 256],
    sync: bool,
) -> Result<(), WorldStorageError> {
    let mut value = Vec::with_capacity(768);
    for height in height_map {
        value.extend_from_slice(&height.to_le_bytes());
    }
    value.extend_from_slice(biome_ids);
    let key = if dimension_id == 0 {
        chunk_key(chunk_x, chunk_z, BedrockKeyType::Data2d).to_vec()
    } else {
        dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::Data2d).to_vec()
    };
    database.put(&key, &value, sync)?;
    Ok(())
}

/// Reads the 768-byte Nukkit-MOT DATA_2D record; absent records yield zero-filled arrays.
pub fn load_chunk_data2d(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
) -> Result<Option<([u16; 256], [u8; 256])>, WorldStorageError> {
    let key = if dimension_id == 0 {
        chunk_key(chunk_x, chunk_z, BedrockKeyType::Data2d).to_vec()
    } else {
        dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::Data2d).to_vec()
    };
    let Some(value) = database.get(&key)? else {
        return Ok(None);
    };
    if value.len() < 768 {
        return Err(WorldStorageError::InvalidData2dLength(value.len()));
    }
    let mut height_map = [0u16; 256];
    for (index, height) in height_map.iter_mut().enumerate() {
        let offset = index * 2;
        *height = u16::from_le_bytes([value[offset], value[offset + 1]]);
    }
    let mut biome_ids = [0u8; 256];
    biome_ids.copy_from_slice(&value[512..768]);
    Ok(Some((height_map, biome_ids)))
}

/// Nukkit-MOT's DATA_3D copy-last marker (0x7f shifted left, plus runtime flag).
const DATA_3D_COPY_LAST_MARKER: u8 = 0xff;

/// Saves height map and one runtime-palette biome storage per dimension section.
pub fn save_chunk_data3d(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    height_map: &[u16; 256],
    biome_sections: &[PalettedStorage],
    sync: bool,
) -> Result<(), WorldStorageError> {
    let mut value = Vec::new();
    for height in height_map {
        value.extend_from_slice(&height.to_le_bytes());
    }
    let mut previous: Option<&PalettedStorage> = None;
    for storage in biome_sections {
        if previous.is_some_and(|last| last == storage) {
            value.push(DATA_3D_COPY_LAST_MARKER);
        } else {
            value.extend_from_slice(&crate::palette::encode_runtime_storage(storage));
        }
        previous = Some(storage);
    }
    let key = if dimension_id == 0 {
        chunk_key(chunk_x, chunk_z, BedrockKeyType::Data3d).to_vec()
    } else {
        dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::Data3d).to_vec()
    };
    database.put(&key, &value, sync)?;
    Ok(())
}

/// Loads DATA_3D biome palettes. Missing trailing sections inherit the preceding palette,
/// matching Nukkit-MOT's compatibility behavior for shortened records.
pub fn load_chunk_data3d(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    section_count: usize,
) -> Result<Option<([u16; 256], Vec<PalettedStorage>)>, WorldStorageError> {
    let key = if dimension_id == 0 {
        chunk_key(chunk_x, chunk_z, BedrockKeyType::Data3d).to_vec()
    } else {
        dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::Data3d).to_vec()
    };
    let Some(value) = database.get(&key)? else {
        return Ok(None);
    };
    if value.is_empty() {
        return Ok(None);
    }
    if value.len() < 512 {
        return Err(WorldStorageError::InvalidData3dLength(value.len()));
    }
    let mut height_map = [0u16; 256];
    for (index, height) in height_map.iter_mut().enumerate() {
        let offset = index * 2;
        *height = u16::from_le_bytes([value[offset], value[offset + 1]]);
    }
    let mut sections = Vec::with_capacity(section_count);
    let mut offset = 512;
    for index in 0..section_count {
        if offset >= value.len() {
            sections.push(
                sections
                    .last()
                    .cloned()
                    .unwrap_or_else(|| PalettedStorage::new(0)),
            );
            continue;
        }
        if (value[offset] >> 1) == 0x7f {
            if index == 0 {
                return Err(WorldStorageError::Palette(
                    "first DATA_3D biome section cannot copy a previous section".into(),
                ));
            }
            sections.push(sections[index - 1].clone());
            offset += 1;
            continue;
        }
        let (storage, consumed) = crate::palette::decode_runtime_storage(&value[offset..])
            .map_err(|error| WorldStorageError::Palette(format!("{error:?}")))?;
        if consumed == 0 {
            return Err(WorldStorageError::Palette(
                "zero-length biome palette".into(),
            ));
        }
        sections.push(storage);
        offset += consumed;
    }
    Ok(Some((height_map, sections)))
}

/// Loads and decodes a sub-chunk using the legacy format selected by its stored version byte.
///
/// The legacy block resolver converts old numeric block ID/data pairs; the state resolver
/// converts persistent vanilla block-state NBT entries to this server's runtime IDs.
pub fn load_subchunk_compatible<F, L>(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    section_y: i8,
    mut runtime_for_state: F,
    mut runtime_for_legacy: L,
) -> Result<Option<(i8, Vec<PalettedStorage>)>, WorldStorageError>
where
    F: FnMut(usize, &NbtValue) -> Option<u32>,
    L: FnMut(u16, u8) -> u32,
{
    let Some(bytes) = load_subchunk_raw(database, chunk_x, chunk_z, dimension_id, section_y)?
    else {
        return Ok(None);
    };
    let decoded = decode_subchunk_compatible(
        &bytes,
        section_y,
        |layer, state| runtime_for_state(layer, state),
        |block_id, metadata| runtime_for_legacy(block_id, metadata),
    )?;
    Ok(Some(decoded))
}

/// Loads the concatenated little-endian NBT compounds stored under Nukkit's BLOCK_ENTITIES key.
pub fn load_block_entities(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
) -> Result<Vec<NbtValue>, WorldStorageError> {
    let key = if dimension_id == 0 {
        chunk_key(chunk_x, chunk_z, BedrockKeyType::BlockEntities).to_vec()
    } else {
        dimension_chunk_key(
            chunk_x,
            chunk_z,
            dimension_id,
            BedrockKeyType::BlockEntities,
        )
        .to_vec()
    };
    let Some(value) = database.get(&key)? else {
        return Ok(Vec::new());
    };
    let mut entities = Vec::new();
    let mut offset = 0;
    while offset < value.len() {
        let (_, entity, consumed) = crate::nbt::decode_root_prefix(&value[offset..])
            .map_err(|error| WorldStorageError::Nbt(format!("{error:?}")))?;
        if consumed == 0 {
            return Err(WorldStorageError::Nbt("zero-length NBT record".into()));
        }
        entities.push(entity);
        offset += consumed;
    }
    Ok(entities)
}

/// Saves block entities as consecutive little-endian named-root NBT compounds, matching Nukkit-MOT.
pub fn save_block_entities(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    entities: &[NbtValue],
    sync: bool,
) -> Result<(), WorldStorageError> {
    let key = if dimension_id == 0 {
        chunk_key(chunk_x, chunk_z, BedrockKeyType::BlockEntities).to_vec()
    } else {
        dimension_chunk_key(
            chunk_x,
            chunk_z,
            dimension_id,
            BedrockKeyType::BlockEntities,
        )
        .to_vec()
    };
    if entities.is_empty() {
        database.delete(&key, sync)?;
        return Ok(());
    }

    let mut value = Vec::new();
    for entity in entities {
        let encoded = crate::nbt::encode_root("", entity)
            .map_err(|error| WorldStorageError::Nbt(format!("{error:?}")))?;
        value.extend_from_slice(&encoded);
    }
    database.put(&key, &value, sync)?;
    Ok(())
}

/// Loads legacy Nukkit entity NBT records from the ENTITIES chunk key.
/// Current actor-digest storage is a separate format and is not decoded here yet.
pub fn load_legacy_entities(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
) -> Result<Vec<NbtValue>, WorldStorageError> {
    let key = if dimension_id == 0 {
        chunk_key(chunk_x, chunk_z, BedrockKeyType::Entities).to_vec()
    } else {
        dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::Entities).to_vec()
    };
    let Some(value) = database.get(&key)? else {
        return Ok(Vec::new());
    };
    let mut entities = Vec::new();
    let mut offset = 0;
    while offset < value.len() {
        let (_, entity, consumed) = crate::nbt::decode_root_prefix(&value[offset..])
            .map_err(|error| WorldStorageError::Nbt(format!("{error:?}")))?;
        if consumed == 0 {
            return Err(WorldStorageError::Nbt(
                "zero-length entity NBT record".into(),
            ));
        }
        entities.push(entity);
        offset += consumed;
    }
    Ok(entities)
}

/// Writes legacy concatenated entity NBT records. New actor-record storage remains separate.
pub fn save_legacy_entities(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    entities: &[NbtValue],
    sync: bool,
) -> Result<(), WorldStorageError> {
    let key = if dimension_id == 0 {
        chunk_key(chunk_x, chunk_z, BedrockKeyType::Entities).to_vec()
    } else {
        dimension_chunk_key(chunk_x, chunk_z, dimension_id, BedrockKeyType::Entities).to_vec()
    };
    if entities.is_empty() {
        database.delete(&key, sync)?;
        return Ok(());
    }
    let mut value = Vec::new();
    for entity in entities {
        let encoded = crate::nbt::encode_root("", entity)
            .map_err(|error| WorldStorageError::Nbt(format!("{error:?}")))?;
        value.extend_from_slice(&encoded);
    }
    database.put(&key, &value, sync)?;
    Ok(())
}

/// One opaque modern Bedrock actor record. Raw NBT is preserved byte-for-byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorRecord {
    pub storage_key: [u8; 8],
    pub raw_nbt: Vec<u8>,
}

/// Reads the modern per-chunk actor digest and its referenced actor NBT records.
/// The digest is a sequence of 8-byte big-endian storage IDs.
pub fn load_actor_records(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
) -> Result<Option<Vec<ActorRecord>>, WorldStorageError> {
    let digest_key = actor_digest_key(chunk_x, chunk_z, dimension_id);
    let Some(digest) = database.get(&digest_key)? else {
        return Ok(None);
    };
    let mut records = Vec::with_capacity(digest.len() / 8);
    for bytes in digest.chunks_exact(8) {
        let storage_key: [u8; 8] = bytes.try_into().expect("eight-byte digest item");
        if let Some(raw_nbt) = database.get(&actor_record_key(&storage_key))? {
            records.push(ActorRecord {
                storage_key,
                raw_nbt: raw_nbt.to_vec(),
            });
        }
    }
    Ok(Some(records))
}

/// Saves modern actor records and the chunk digest in one LevelDB batch.
/// Stale records referenced by the previous digest are deleted atomically.
pub fn save_actor_records(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    records: &[ActorRecord],
    sync: bool,
) -> Result<(), WorldStorageError> {
    let digest_key = actor_digest_key(chunk_x, chunk_z, dimension_id);
    let old_digest = database.get(&digest_key)?;
    let mut retained = HashSet::with_capacity(records.len());
    let mut digest = Vec::with_capacity(records.len() * 8);
    let mut batch = WriteBatch::new();

    for record in records {
        if !retained.insert(record.storage_key) {
            continue;
        }
        digest.extend_from_slice(&record.storage_key);
        batch.put(
            Bytes::from(actor_record_key(&record.storage_key)),
            Bytes::copy_from_slice(&record.raw_nbt),
        );
    }

    if digest.is_empty() {
        batch.delete(Bytes::from(digest_key));
    } else {
        batch.put(Bytes::from(digest_key), Bytes::from(digest));
    }

    if let Some(old_digest) = old_digest {
        for bytes in old_digest.chunks_exact(8) {
            let key: [u8; 8] = bytes.try_into().expect("eight-byte digest item");
            if !retained.contains(&key) {
                batch.delete(Bytes::from(actor_record_key(&key)));
            }
        }
    }
    database.write_batch(batch, sync)?;
    Ok(())
}

/// Nukkit-MOT derives the modern actor storage key from the entity UniqueID.
pub fn actor_key_from_unique_id(unique_entity_id: i64) -> [u8; 8] {
    actor_storage_key(unique_entity_id)
}

/// Reads one raw sub-chunk value without interpreting its palette version.
pub fn load_subchunk_raw(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    section_y: i8,
) -> Result<Option<Vec<u8>>, WorldStorageError> {
    let key = if dimension_id == 0 {
        sub_chunk_key(chunk_x, chunk_z, section_y).to_vec()
    } else {
        dimension_sub_chunk_key(chunk_x, chunk_z, dimension_id, section_y).to_vec()
    };
    Ok(database.get(&key)?.map(|value| value.to_vec()))
}

/// Persists one sub-chunk in the selected Bedrock dimension.
pub fn save_subchunk<F>(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    section_y: i8,
    layers: &[PalettedStorage],
    state_for_runtime: F,
    sync: bool,
) -> Result<(), WorldStorageError>
where
    F: FnMut(usize, u32) -> Option<NbtValue>,
{
    let value = encode_subchunk_v9(section_y, layers, state_for_runtime)?;
    let key = if dimension_id == 0 {
        sub_chunk_key(chunk_x, chunk_z, section_y).to_vec()
    } else {
        dimension_sub_chunk_key(chunk_x, chunk_z, dimension_id, section_y).to_vec()
    };
    database.put(&key, &value, sync)?;
    Ok(())
}

/// Loads and validates one persisted version-9 sub-chunk.
pub fn load_subchunk(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    section_y: i8,
) -> Result<Option<Bytes>, WorldStorageError> {
    let key = if dimension_id == 0 {
        sub_chunk_key(chunk_x, chunk_z, section_y).to_vec()
    } else {
        dimension_sub_chunk_key(chunk_x, chunk_z, dimension_id, section_y).to_vec()
    };
    let Some(value) = database.get(&key)? else {
        return Ok(None);
    };
    let (layers, stored_y) = decode_subchunk_v9_header(&value)?;
    if stored_y != section_y {
        return Err(WorldStorageError::SubChunk(SubChunkError::Truncated));
    }
    if layers == 0 {
        return Err(WorldStorageError::SubChunk(
            SubChunkError::InvalidLayerCount,
        ));
    }
    Ok(Some(value))
}

/// Loads a sub-chunk and resolves each persisted vanilla state through the block registry.
pub fn load_subchunk_decoded<F>(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    section_y: i8,
    runtime_for_state: F,
) -> Result<Option<Vec<PalettedStorage>>, WorldStorageError>
where
    F: FnMut(usize, &NbtValue) -> Option<u32>,
{
    let Some(value) = load_subchunk(database, chunk_x, chunk_z, dimension_id, section_y)? else {
        return Ok(None);
    };
    let (_, layers) = decode_subchunk_v9(&value, runtime_for_state)?;
    Ok(Some(layers))
}

/// Removes a sub-chunk key, preventing deleted sections from reappearing on reload.
pub fn delete_subchunk(
    database: &BedrockDatabase,
    chunk_x: i32,
    chunk_z: i32,
    dimension_id: i32,
    section_y: i8,
    sync: bool,
) -> Result<(), WorldStorageError> {
    let key = if dimension_id == 0 {
        sub_chunk_key(chunk_x, chunk_z, section_y).to_vec()
    } else {
        dimension_sub_chunk_key(chunk_x, chunk_z, dimension_id, section_y).to_vec()
    };
    database.delete(&key, sync)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::NbtValue;

    fn state(runtime_id: u32) -> Option<NbtValue> {
        Some(NbtValue::Compound(vec![
            (
                "name".into(),
                NbtValue::String(
                    if runtime_id == 0 {
                        "minecraft:air"
                    } else {
                        "minecraft:stone"
                    }
                    .into(),
                ),
            ),
            ("states".into(), NbtValue::Compound(vec![])),
            ("version".into(), NbtValue::Int(18168865)),
        ]))
    }

    fn runtime_id_for_state(state: &NbtValue) -> Option<u32> {
        match state {
            NbtValue::Compound(entries)
                if entries.iter().any(|(name, value)| {
                    name == "name" && *value == NbtValue::String("minecraft:stone".into())
                }) =>
            {
                Some(83)
            }
            NbtValue::Compound(_) => Some(0),
            _ => None,
        }
    }

    #[test]
    fn chunk_column_loader_applies_legacy_block_extra_data_to_second_layer() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        save_chunk_metadata(&database, 6, -2, 0, ChunkState::Finished, true).unwrap();

        let layers = vec![PalettedStorage::new(0), PalettedStorage::new(0)];
        save_subchunk(&database, 6, -2, 0, 0, &layers, |_, id| state(id), true).unwrap();

        let x = 2i32;
        let z = 3i32;
        let y = 4i32;
        let packed_position = (x << 12) | (z << 8) | (y & 0xff);
        let full_block = 5u16 | (3u16 << 8);
        let mut extra = Vec::new();
        extra.extend_from_slice(&1i32.to_le_bytes());
        extra.extend_from_slice(&packed_position.to_le_bytes());
        extra.extend_from_slice(&full_block.to_le_bytes());
        let extra_key = chunk_key(6, -2, BedrockKeyType::BlockExtraData);
        database.put(&extra_key, &extra, true).unwrap();

        let column = load_chunk_column_snapshot(
            &database,
            6,
            -2,
            0,
            0,
            0,
            |_, _| Some(0),
            |id, data| u32::from(id) * 16 + u32::from(data),
        )
        .unwrap()
        .unwrap();

        assert_eq!(
            column.subchunks[&0][0].get(2 * 256 + 3 * 16 + 4).unwrap(),
            0
        );
        assert_eq!(
            column.subchunks[&0][1].get(2 * 256 + 3 * 16 + 4).unwrap(),
            83
        );
    }

    #[test]
    fn saving_chunk_metadata_preserves_legacy_block_extra_data() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let key = chunk_key(4, -7, BedrockKeyType::BlockExtraData);
        let value = [1, 2, 3, 4, 5, 6];
        database.put(&key, &value, true).unwrap();

        save_chunk_metadata(&database, 4, -7, 0, ChunkState::Finished, true).unwrap();

        assert_eq!(database.get(&key).unwrap().as_deref(), Some(&value[..]));
    }

    #[test]
    fn saves_and_loads_nukkit_chunk_metadata_atomically() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        save_chunk_metadata(&database, -3, 8, 0, ChunkState::Populated, true)
            .expect("save chunk metadata");
        assert_eq!(
            load_chunk_state(&database, -3, 8, 0).unwrap(),
            ChunkState::Populated
        );
        assert_eq!(
            load_chunk_version(&database, -3, 8, 0).unwrap(),
            Some(CURRENT_LEVEL_CHUNK_VERSION)
        );
        let legacy_key = chunk_key(-3, 8, BedrockKeyType::VersionOld);
        assert_eq!(
            database.get(&legacy_key).unwrap().as_deref(),
            Some(&[CURRENT_LEVEL_LEGACY_CHUNK_VERSION][..])
        );
    }

    #[test]
    fn missing_chunk_finalization_defaults_to_finished() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        assert_eq!(
            load_chunk_state(&database, 0, 0, 0).unwrap(),
            ChunkState::Finished
        );
        assert_eq!(load_chunk_version(&database, 0, 0, 0).unwrap(), None);
    }

    #[test]
    fn stores_chunk_metadata_in_non_overworld_dimension_namespace() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        save_chunk_metadata(&database, 1, 2, 1, ChunkState::Generated, true)
            .expect("save nether chunk metadata");
        assert_eq!(
            load_chunk_state(&database, 1, 2, 1).unwrap(),
            ChunkState::Generated
        );
        assert_eq!(
            load_chunk_state(&database, 1, 2, 0).unwrap(),
            ChunkState::Finished
        );
    }

    #[test]
    fn saves_and_loads_nukkit_data2d_heightmap_and_biomes() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let mut heights = [0u16; 256];
        let mut biomes = [0u8; 256];
        heights[0] = 320;
        heights[255] = 64;
        biomes[0] = 7;
        biomes[255] = 42;
        save_chunk_data2d(&database, -2, 9, 0, &heights, &biomes, true).expect("save DATA_2D");
        let key = chunk_key(-2, 9, BedrockKeyType::Data2d);
        let mut extended = database.get(&key).unwrap().unwrap().to_vec();
        extended.extend_from_slice(&[0xaa, 0xbb]);
        database.put(&key, &extended, true).unwrap();

        let (loaded_heights, loaded_biomes) =
            load_chunk_data2d(&database, -2, 9, 0).unwrap().unwrap();
        assert_eq!(loaded_heights, heights);
        assert_eq!(loaded_biomes, biomes);
    }

    #[test]
    fn missing_data2d_returns_none() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        assert!(load_chunk_data2d(&database, 0, 0, 0).unwrap().is_none());
    }

    #[test]
    fn data3d_roundtrips_heightmap_biomes_and_copy_last_marker() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let mut heights = [0u16; 256];
        heights[0] = 300;
        heights[255] = 64;
        let mut plains = PalettedStorage::new(2);
        plains.set(4, 3).unwrap();
        let mut desert = PalettedStorage::new(1);
        desert.set(0, 4).unwrap();
        let biomes = vec![plains.clone(), plains, desert.clone(), desert];
        save_chunk_data3d(&database, -7, 5, 0, &heights, &biomes, true).expect("save DATA_3D");
        let (loaded_heights, loaded_biomes) =
            load_chunk_data3d(&database, -7, 5, 0, 4).unwrap().unwrap();
        assert_eq!(loaded_heights, heights);
        assert_eq!(loaded_biomes, biomes);
    }

    #[test]
    fn data3d_copy_marker_matches_nukkit_header_mask() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let first = PalettedStorage::new(2);
        let mut value = vec![0; 512];
        value.extend_from_slice(&crate::palette::encode_runtime_storage(&first));
        // Nukkit checks header >> 1 == 0x7f, so both 0xff and 0xfe
        // are interpreted as COPY_LAST_MARKER.
        value.push(0xfe);
        database
            .put(&chunk_key(3, -5, BedrockKeyType::Data3d), &value, true)
            .unwrap();

        let (_, sections) = load_chunk_data3d(&database, 3, -5, 0, 2)
            .unwrap()
            .expect("DATA_3D record");
        assert_eq!(sections, vec![first.clone(), first]);
    }

    #[test]
    fn block_entities_roundtrip_as_concatenated_little_endian_nbt() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let entities = vec![
            NbtValue::Compound(vec![
                ("id".into(), NbtValue::String("Chest".into())),
                ("x".into(), NbtValue::Int(-4)),
                ("y".into(), NbtValue::Int(64)),
                ("z".into(), NbtValue::Int(9)),
            ]),
            NbtValue::Compound(vec![
                ("id".into(), NbtValue::String("Sign".into())),
                ("x".into(), NbtValue::Int(1)),
            ]),
        ];
        save_block_entities(&database, -1, 2, 0, &entities, true).expect("save block entities");
        assert_eq!(load_block_entities(&database, -1, 2, 0).unwrap(), entities);
        save_block_entities(&database, -1, 2, 0, &[], true).expect("delete block entities");
        assert!(load_block_entities(&database, -1, 2, 0).unwrap().is_empty());
    }

    #[test]
    fn block_entities_use_dimension_specific_keys() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let entities = vec![NbtValue::Compound(vec![(
            "id".into(),
            NbtValue::String("Test".into()),
        )])];
        save_block_entities(&database, 3, 4, 1, &entities, true)
            .expect("save dimension block entities");
        assert_eq!(load_block_entities(&database, 3, 4, 1).unwrap(), entities);
        assert!(load_block_entities(&database, 3, 4, 0).unwrap().is_empty());
    }

    #[test]
    fn legacy_entities_roundtrip_using_nukkit_entity_key() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let entities = vec![NbtValue::Compound(vec![
            ("id".into(), NbtValue::String("minecraft:pig".into())),
            (
                "Pos".into(),
                NbtValue::List(vec![
                    NbtValue::Double(1.0),
                    NbtValue::Double(64.0),
                    NbtValue::Double(-2.0),
                ]),
            ),
        ])];
        save_legacy_entities(&database, -2, 4, 0, &entities, true).expect("save legacy entities");
        assert_eq!(load_legacy_entities(&database, -2, 4, 0).unwrap(), entities);
    }

    #[test]
    fn saves_loads_and_deletes_overworld_subchunk() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let mut layer = PalettedStorage::new(0);
        layer.set(0, 1).unwrap();

        save_subchunk(&database, -3, 8, 0, -4, &[layer], |_, id| state(id), true)
            .expect("save subchunk");
        let loaded = load_subchunk(&database, -3, 8, 0, -4)
            .expect("load subchunk")
            .expect("subchunk exists");
        assert_eq!(decode_subchunk_v9_header(&loaded).unwrap(), (1, -4));

        delete_subchunk(&database, -3, 8, 0, -4, true).expect("delete subchunk");
        assert!(load_subchunk(&database, -3, 8, 0, -4)
            .expect("load deleted subchunk")
            .is_none());
    }

    #[test]
    fn loads_decoded_palette_with_runtime_registry_callback() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let mut layer = PalettedStorage::new(0);
        layer.set(31, 5).unwrap();
        save_subchunk(&database, 4, -2, 0, 3, &[layer], |_, id| state(id), true)
            .expect("save subchunk");
        let loaded = load_subchunk_decoded(&database, 4, -2, 0, 3, |_, value| {
            let entries = match value {
                NbtValue::Compound(entries) => entries,
                _ => return None,
            };
            let name = entries.iter().find_map(|(key, value)| {
                if key == "name" {
                    if let NbtValue::String(name) = value {
                        Some(name.as_str())
                    } else {
                        None
                    }
                } else {
                    None
                }
            })?;
            match name {
                "minecraft:air" => Some(0),
                "minecraft:stone" => Some(5),
                _ => None,
            }
        })
        .expect("decode stored palette")
        .expect("stored subchunk");
        assert_eq!(loaded[0].get(31).unwrap(), 5);
    }

    #[test]
    fn stores_non_overworld_dimension_key_separately() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let layer = PalettedStorage::new(0);
        save_subchunk(&database, 1, 2, 1, 0, &[layer], |_, id| state(id), true)
            .expect("save nether subchunk");
        assert!(load_subchunk(&database, 1, 2, 1, 0)
            .expect("load nether subchunk")
            .is_some());
        assert!(load_subchunk(&database, 1, 2, 0, 0)
            .expect("load overworld subchunk")
            .is_none());
    }

    #[test]
    fn modern_actor_digest_roundtrips_and_cleans_stale_records() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let first = ActorRecord {
            storage_key: actor_key_from_unique_id(42),
            raw_nbt: vec![10, 0, 0, 0],
        };
        let stale = ActorRecord {
            storage_key: actor_key_from_unique_id(99),
            raw_nbt: vec![10, 0, 0, 0],
        };
        save_actor_records(&database, -4, 7, 0, &[first.clone(), stale.clone()], true)
            .expect("save actors");
        assert_eq!(
            load_actor_records(&database, -4, 7, 0).unwrap(),
            Some(vec![first.clone(), stale.clone()])
        );

        save_actor_records(&database, -4, 7, 0, &[first.clone()], true)
            .expect("replace actor snapshot");
        assert_eq!(
            load_actor_records(&database, -4, 7, 0).unwrap(),
            Some(vec![first.clone()])
        );
        assert_eq!(
            database.get(&actor_record_key(&stale.storage_key)).unwrap(),
            None
        );
    }

    #[test]
    fn modern_actor_storage_is_dimension_scoped_and_empty_snapshot_deletes_digest() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let actor = ActorRecord {
            storage_key: actor_key_from_unique_id(-123),
            raw_nbt: vec![10, 0, 0, 0],
        };
        save_actor_records(&database, 1, 2, 1, &[actor.clone()], true).expect("save nether actor");
        assert_eq!(load_actor_records(&database, 1, 2, 0).unwrap(), None);
        assert_eq!(
            load_actor_records(&database, 1, 2, 1).unwrap(),
            Some(vec![actor])
        );
        save_actor_records(&database, 1, 2, 1, &[], true).expect("delete actor snapshot");
        assert_eq!(load_actor_records(&database, 1, 2, 1).unwrap(), None);
    }

    #[test]
    fn chunk_column_header_uses_nukkit_version_fallback_and_state() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        assert!(!chunk_exists(&database, -7, 2, 0).unwrap());
        assert_eq!(load_chunk_column_header(&database, -7, 2, 0).unwrap(), None);

        let primary = chunk_key(-7, 2, BedrockKeyType::Version);
        let legacy = chunk_key(-7, 2, BedrockKeyType::VersionOld);
        database.put(&primary, &[1, 2], true).unwrap();
        database
            .put(&legacy, &[CURRENT_LEVEL_CHUNK_VERSION], true)
            .unwrap();
        database
            .put(
                &chunk_key(-7, 2, BedrockKeyType::StateFinalization),
                &[2, 0, 0, 0],
                true,
            )
            .unwrap();

        assert!(chunk_exists(&database, -7, 2, 0).unwrap());
        assert_eq!(
            load_chunk_column_header(&database, -7, 2, 0).unwrap(),
            Some(ChunkColumnHeader {
                version: CURRENT_LEVEL_CHUNK_VERSION,
                state: ChunkState::Finished,
            })
        );
    }

    #[test]
    fn loads_chunk_column_snapshot_from_legacy_section_and_data2d() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        save_chunk_metadata(&database, -3, 8, 0, ChunkState::Populated, true)
            .expect("save chunk metadata");

        database
            .put(&chunk_key(-3, 8, BedrockKeyType::Version), &[6], true)
            .unwrap();

        let mut height_map = [0u16; 256];
        let mut biome_ids = [0u8; 256];
        height_map[0] = 250;
        biome_ids[0] = 7;
        save_chunk_data2d(&database, -3, 8, 0, &height_map, &biome_ids, true).unwrap();

        let mut legacy_subchunk = vec![0];
        let mut block_ids = [0u8; 4096];
        let mut metadata = [0u8; 2048];
        block_ids[19] = 5;
        metadata[19 >> 1] = 0x30;
        legacy_subchunk.extend_from_slice(&block_ids);
        legacy_subchunk.extend_from_slice(&metadata);
        database
            .put(&sub_chunk_key(-3, 8, -1), &legacy_subchunk, true)
            .unwrap();

        let block_entities = vec![NbtValue::Compound(vec![(
            "id".into(),
            NbtValue::String("Chest".into()),
        )])];
        save_block_entities(&database, -3, 8, 0, &block_entities, true).unwrap();

        let legacy_entities = vec![NbtValue::Compound(vec![(
            "id".into(),
            NbtValue::String("minecraft:pig".into()),
        )])];
        save_legacy_entities(&database, -3, 8, 0, &legacy_entities, true).unwrap();

        let actor = ActorRecord {
            storage_key: actor_key_from_unique_id(42),
            raw_nbt: vec![10, 0, 0, 0],
        };
        save_actor_records(&database, -3, 8, 0, &[actor.clone()], true).unwrap();

        let column = load_chunk_column_snapshot(
            &database,
            -3,
            8,
            0,
            -1,
            0,
            |_, _| None,
            |id, data| u32::from(id) * 16 + u32::from(data),
        )
        .unwrap()
        .unwrap();

        assert_eq!(column.header.version, 6);
        assert!(column.needs_rewrite);
        assert_eq!(column.subchunks[&-1][0].get(19).unwrap(), 83);
        assert_eq!(column.subchunks.len(), 1);
        assert_eq!(column.height_map, height_map);
        assert_eq!(column.biomes_2d, Some(biome_ids));
        assert!(column.biomes_3d.is_none());
        assert_eq!(column.block_entities, block_entities);
        assert_eq!(column.actor_records, Some(vec![actor]));
        assert_eq!(column.legacy_entities, legacy_entities);
    }

    #[test]
    fn saving_loaded_extra_blocks_migrates_them_into_subchunk_storage() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        save_chunk_metadata(&database, 8, -4, 0, ChunkState::Finished, true).unwrap();
        let layers = vec![PalettedStorage::new(0), PalettedStorage::new(0)];
        save_subchunk(&database, 8, -4, 0, 0, &layers, |_, id| state(id), true).unwrap();

        let packed_position: i32 = (2 << 12) | (3 << 8) | 4;
        let mut extra = Vec::new();
        extra.extend_from_slice(&1i32.to_le_bytes());
        extra.extend_from_slice(&packed_position.to_le_bytes());
        extra.extend_from_slice(&(5u16 | (3u16 << 8)).to_le_bytes());
        let extra_key = chunk_key(8, -4, BedrockKeyType::BlockExtraData);
        database.put(&extra_key, &extra, true).unwrap();

        let snapshot = load_chunk_column_snapshot(
            &database,
            8,
            -4,
            0,
            0,
            0,
            |_, _| Some(0),
            |id, data| u32::from(id) * 16 + u32::from(data),
        )
        .unwrap()
        .unwrap();

        save_chunk_column_snapshot(
            &database,
            8,
            -4,
            0,
            0,
            0,
            &snapshot,
            |_, runtime_id| state(runtime_id),
            true,
        )
        .unwrap();

        assert!(database.get(&extra_key).unwrap().is_none());
        let reloaded = load_chunk_column_snapshot(
            &database,
            8,
            -4,
            0,
            0,
            0,
            |_, state| runtime_id_for_state(state),
            |id, data| u32::from(id) * 16 + u32::from(data),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            reloaded.subchunks[&0][1].get(2 * 256 + 3 * 16 + 4).unwrap(),
            83
        );
    }

    #[test]
    fn legacy_extra_blocks_use_pre_v3_coordinate_packing() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        save_chunk_metadata(&database, 8, -4, 0, ChunkState::Finished, true).unwrap();
        let version_key = chunk_key(8, -4, BedrockKeyType::Version);
        database.put(&version_key, &[2], true).unwrap();
        let layers = vec![PalettedStorage::new(0), PalettedStorage::new(0)];
        save_subchunk(&database, 8, -4, 0, 0, &layers, |_, id| state(id), true).unwrap();

        let packed_position: i32 = (2 << 11) | (3 << 7) | 4;
        let mut extra = Vec::new();
        extra.extend_from_slice(&1i32.to_le_bytes());
        extra.extend_from_slice(&packed_position.to_le_bytes());
        extra.extend_from_slice(&(5u16 | (3u16 << 8)).to_le_bytes());
        let extra_key = chunk_key(8, -4, BedrockKeyType::BlockExtraData);
        database.put(&extra_key, &extra, true).unwrap();

        let snapshot = load_chunk_column_snapshot(
            &database,
            8,
            -4,
            0,
            0,
            0,
            |_, _| Some(0),
            |id, data| u32::from(id) * 16 + u32::from(data),
        )
        .unwrap()
        .unwrap();

        assert_eq!(
            snapshot.subchunks[&0][1].get(2 * 256 + 3 * 16 + 4).unwrap(),
            83
        );
    }

    #[test]
    fn raw_subchunk_reader_preserves_unknown_value_bytes() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let key = sub_chunk_key(3, -9, -4);
        let raw = vec![0xaa, 0xbb, 0xcc, 0xdd];
        database.put(&key, &raw, true).unwrap();
        assert_eq!(
            load_subchunk_raw(&database, 3, -9, 0, -4).unwrap(),
            Some(raw)
        );
    }

    #[test]
    fn chunk_column_snapshot_prefers_data3d_over_data2d() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        save_chunk_metadata(&database, 2, -5, 0, ChunkState::Finished, true)
            .expect("save metadata");

        let mut heights_3d = [0u16; 256];
        heights_3d[9] = 88;
        let mut heights_2d = [0u16; 256];
        heights_2d[9] = 12;
        let biome_3d = PalettedStorage::new(4);
        save_chunk_data3d(&database, 2, -5, 0, &heights_3d, &[biome_3d.clone()], true)
            .expect("save DATA_3D");
        save_chunk_data2d(&database, 2, -5, 0, &heights_2d, &[3; 256], true).expect("save DATA_2D");

        let column = load_chunk_column_snapshot(
            &database,
            2,
            -5,
            0,
            -1,
            -1,
            |_, _| Some(0),
            |id, data| u32::from(id) + u32::from(data),
        )
        .expect("load chunk column")
        .expect("chunk exists");

        assert_eq!(column.height_map, heights_3d);
        assert_eq!(column.biomes_2d, None);
        assert_eq!(column.biomes_3d, Some(vec![biome_3d]));
    }
    #[test]
    fn saves_chunk_column_snapshot_atomically_and_loads_it_back() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");

        let mut blocks = PalettedStorage::new(0);
        blocks.set(29, 1).unwrap();
        let biome = PalettedStorage::new(4);
        let actor = ActorRecord {
            storage_key: actor_key_from_unique_id(345),
            raw_nbt: vec![10, 0, 0, 0, 77],
        };
        let block_entities = vec![NbtValue::Compound(vec![
            ("id".into(), NbtValue::String("Chest".into())),
            ("x".into(), NbtValue::Int(4)),
        ])];
        let mut height_map = [0u16; 256];
        height_map[12] = 93;

        let mut subchunks = BTreeMap::new();
        subchunks.insert(-1, vec![blocks]);
        let snapshot = ChunkColumnSnapshot {
            header: ChunkColumnHeader {
                version: CURRENT_LEVEL_CHUNK_VERSION,
                state: ChunkState::Finished,
            },
            needs_rewrite: false,
            subchunks,
            height_map,
            biomes_2d: None,
            biomes_3d: Some(vec![biome.clone(), biome.clone()]),
            block_entities: block_entities.clone(),
            actor_records: Some(vec![actor.clone()]),
            legacy_entities: Vec::new(),
            pending_ticks: Some(vec![PendingBlockTick {
                x: -7,
                y: 66,
                z: 12,
                delay: 24,
                priority: 2,
                block_state: Some(NbtValue::Compound(vec![
                    (
                        "name".into(),
                        NbtValue::String("minecraft:redstone_wire".into()),
                    ),
                    (
                        "states".into(),
                        NbtValue::Compound(vec![(
                            "redstone_north".into(),
                            NbtValue::String("side".into()),
                        )]),
                    ),
                ])),
                legacy_tile_id: None,
            }]),
        };

        save_chunk_column_snapshot(
            &database,
            -6,
            9,
            0,
            -1,
            0,
            &snapshot,
            |_, runtime_id| state(runtime_id),
            true,
        )
        .expect("save whole column in batch");

        let loaded = load_chunk_column_snapshot(
            &database,
            -6,
            9,
            0,
            -1,
            0,
            |_, _| Some(1),
            |id, data| u32::from(id) * 16 + u32::from(data),
        )
        .expect("load saved column")
        .expect("saved column exists");

        assert_eq!(loaded.header.version, CURRENT_LEVEL_CHUNK_VERSION);
        assert_eq!(loaded.header.state, ChunkState::Finished);
        assert!(!loaded.needs_rewrite);
        assert_eq!(loaded.subchunks[&-1][0].get(29).unwrap(), 1);
        assert_eq!(loaded.height_map, height_map);
        assert_eq!(loaded.biomes_2d, None);
        assert_eq!(loaded.biomes_3d, Some(vec![biome.clone(), biome]));
        assert_eq!(loaded.block_entities, block_entities);
        assert_eq!(loaded.actor_records, Some(vec![actor]));
        assert!(loaded.legacy_entities.is_empty());
        assert_eq!(loaded.pending_ticks, snapshot.pending_ticks);
    }

    #[test]
    fn snapshot_save_without_modern_actors_cleans_old_actor_digest() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let actor = ActorRecord {
            storage_key: actor_key_from_unique_id(901),
            raw_nbt: vec![10, 0, 0, 0],
        };
        save_actor_records(&database, -3, 5, 0, &[actor.clone()], true).unwrap();

        let legacy = NbtValue::Compound(vec![("id".into(), NbtValue::String("Pig".into()))]);
        let snapshot = ChunkColumnSnapshot {
            header: ChunkColumnHeader {
                version: CURRENT_LEVEL_CHUNK_VERSION,
                state: ChunkState::Finished,
            },
            needs_rewrite: false,
            subchunks: BTreeMap::new(),
            height_map: [0; 256],
            biomes_2d: Some([0; 256]),
            biomes_3d: None,
            block_entities: Vec::new(),
            actor_records: None,
            legacy_entities: vec![legacy.clone()],
            pending_ticks: Some(vec![PendingBlockTick {
                x: 8,
                y: 65,
                z: -4,
                delay: 30,
                priority: 1,
                block_state: Some(NbtValue::Compound(vec![
                    ("name".into(), NbtValue::String("minecraft:fire".into())),
                    ("states".into(), NbtValue::Compound(Vec::new())),
                ])),
                legacy_tile_id: None,
            }]),
        };

        save_chunk_column_snapshot(&database, -3, 5, 0, -4, 19, &snapshot, |_, _| None, true)
            .unwrap();

        assert_eq!(load_actor_records(&database, -3, 5, 0).unwrap(), None);
        assert_eq!(
            database.get(&actor_record_key(&actor.storage_key)).unwrap(),
            None
        );
        assert_eq!(
            load_legacy_entities(&database, -3, 5, 0).unwrap(),
            vec![legacy]
        );
    }

    #[test]
    fn saving_data2d_replaces_stale_data3d_record() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        save_chunk_metadata(&database, 3, 7, 0, ChunkState::Finished, true).unwrap();

        let old_biome = PalettedStorage::new(8);
        save_chunk_data3d(&database, 3, 7, 0, &[99; 256], &[old_biome], true).unwrap();

        let mut height_map = [0u16; 256];
        height_map[0] = 17;
        let snapshot = ChunkColumnSnapshot {
            header: ChunkColumnHeader {
                version: CURRENT_LEVEL_CHUNK_VERSION,
                state: ChunkState::Finished,
            },
            needs_rewrite: false,
            subchunks: BTreeMap::new(),
            height_map,
            biomes_2d: Some([5; 256]),
            biomes_3d: None,
            block_entities: Vec::new(),
            actor_records: Some(Vec::new()),
            legacy_entities: Vec::new(),
            pending_ticks: None,
        };

        save_chunk_column_snapshot(&database, 3, 7, 0, -4, 19, &snapshot, |_, _| None, true)
            .unwrap();

        let loaded = load_chunk_column_snapshot(&database, 3, 7, 0, -4, 19, |_, _| None, |_, _| 0)
            .unwrap()
            .unwrap();
        assert_eq!(loaded.height_map, height_map);
        assert_eq!(loaded.biomes_2d, Some([5; 256]));
        assert!(loaded.biomes_3d.is_none());
    }

    #[test]
    fn snapshot_save_rejects_sections_outside_dimension_before_writing() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let mut subchunks = BTreeMap::new();
        subchunks.insert(2, vec![PalettedStorage::new(0)]);
        let snapshot = ChunkColumnSnapshot {
            header: ChunkColumnHeader {
                version: CURRENT_LEVEL_CHUNK_VERSION,
                state: ChunkState::Finished,
            },
            needs_rewrite: false,
            subchunks,
            height_map: [0; 256],
            biomes_2d: Some([0; 256]),
            biomes_3d: None,
            block_entities: Vec::new(),
            actor_records: None,
            legacy_entities: Vec::new(),
            pending_ticks: None,
        };

        assert!(matches!(
            save_chunk_column_snapshot(
                &database,
                1,
                2,
                0,
                -1,
                1,
                &snapshot,
                |_, id| state(id),
                true
            ),
            Err(WorldStorageError::SectionOutsideDimension(2))
        ));
        assert_eq!(load_chunk_column_header(&database, 1, 2, 0).unwrap(), None);
    }
    #[test]
    fn modern_actor_digest_ignores_trailing_partial_key_and_missing_actor_value() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        let stored = actor_key_from_unique_id(888);
        let missing = actor_key_from_unique_id(999);
        let mut digest = Vec::new();
        digest.extend_from_slice(&stored);
        digest.extend_from_slice(&missing);
        digest.extend_from_slice(&[0xaa, 0xbb, 0xcc]);
        database
            .put(&actor_digest_key(-2, 4, 0), &digest, true)
            .unwrap();
        database
            .put(&actor_record_key(&stored), &[10, 0, 0, 0, 1], true)
            .unwrap();

        assert_eq!(
            load_actor_records(&database, -2, 4, 0).unwrap(),
            Some(vec![ActorRecord {
                storage_key: stored,
                raw_nbt: vec![10, 0, 0, 0, 1],
            }])
        );
    }

    #[test]
    fn chunk_column_loader_accepts_legacy_chunk_versions() {
        let directory = tempfile::tempdir().expect("temporary world");
        let database = BedrockDatabase::open_world(directory.path()).expect("open database");
        save_chunk_metadata(&database, -1, 2, 0, ChunkState::Finished, true)
            .expect("save metadata");
        database
            .put(&chunk_key(-1, 2, BedrockKeyType::Version), &[2], true)
            .unwrap();

        assert!(
            load_chunk_column_snapshot(&database, -1, 2, 0, -4, 19, |_, _| Some(0), |_, _| 0,)
                .unwrap()
                .is_some()
        );
    }
}
