//! Connects the Bedrock sub-chunk codec to native LevelDB keys and values.

use crate::bedrock_database::{BedrockDatabase, StorageError};
use crate::leveldb::{dimension_sub_chunk_key, sub_chunk_key};
use crate::nbt::NbtValue;
use crate::palette::PalettedStorage;
use crate::subchunk::{
    decode_subchunk_v9, decode_subchunk_v9_header, encode_subchunk_v9, SubChunkError,
};
use bytes::Bytes;

#[derive(Debug)]
pub enum WorldStorageError {
    Database(StorageError),
    SubChunk(SubChunkError),
}

impl std::fmt::Display for WorldStorageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(formatter, "world database error: {error}"),
            Self::SubChunk(error) => write!(formatter, "sub-chunk error: {error}"),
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
}
