//! Bedrock/Nukkit-MOT level.dat header and little-endian NBT metadata codec.
//!
//! Nukkit-MOT writes: i32 LE storage version, i32 LE NBT payload length,
//! followed by one unnamed little-endian NBT compound.

use crate::nbt::{decode_root, encode_root, NbtError, NbtValue};

pub const CURRENT_STORAGE_VERSION: i32 = 10;
pub const LEVEL_DAT_HEADER_SIZE: usize = 8;
const MAX_LEVEL_DAT_SIZE: usize = 8 * 1024 * 1024 + LEVEL_DAT_HEADER_SIZE;

#[derive(Debug, Clone, PartialEq)]
pub struct LevelDat {
    storage_version: i32,
    data: Vec<(String, NbtValue)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LevelDatError {
    Truncated,
    InvalidLength,
    TooLarge,
    InvalidRootName,
    InvalidRootType,
    Nbt(NbtError),
}

impl std::fmt::Display for LevelDatError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Truncated => formatter.write_str("level.dat header or payload is truncated"),
            Self::InvalidLength => {
                formatter.write_str("level.dat payload length does not match file size")
            }
            Self::TooLarge => formatter.write_str("level.dat exceeds the supported size limit"),
            Self::InvalidRootName => formatter.write_str("level.dat NBT root name must be empty"),
            Self::InvalidRootType => formatter.write_str("level.dat root must be a compound"),
            Self::Nbt(error) => write!(formatter, "level.dat NBT decode failed: {error:?}"),
        }
    }
}

impl std::error::Error for LevelDatError {}

impl From<NbtError> for LevelDatError {
    fn from(error: NbtError) -> Self {
        Self::Nbt(error)
    }
}

impl LevelDat {
    pub fn new(data: Vec<(String, NbtValue)>) -> Self {
        Self {
            storage_version: CURRENT_STORAGE_VERSION,
            data,
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, LevelDatError> {
        if bytes.len() < LEVEL_DAT_HEADER_SIZE {
            return Err(LevelDatError::Truncated);
        }
        if bytes.len() > MAX_LEVEL_DAT_SIZE {
            return Err(LevelDatError::TooLarge);
        }

        let storage_version = i32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let payload_len = i32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if payload_len < 0 {
            return Err(LevelDatError::InvalidLength);
        }
        let payload_len = payload_len as usize;
        if payload_len != bytes.len() - LEVEL_DAT_HEADER_SIZE {
            return Err(LevelDatError::InvalidLength);
        }

        let (root_name, root) = decode_root(&bytes[LEVEL_DAT_HEADER_SIZE..])?;
        if !root_name.is_empty() {
            return Err(LevelDatError::InvalidRootName);
        }
        let NbtValue::Compound(data) = root else {
            return Err(LevelDatError::InvalidRootType);
        };

        Ok(Self {
            storage_version,
            data,
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>, LevelDatError> {
        let payload = encode_root("", &NbtValue::Compound(self.data.clone()))?;
        let payload_len = i32::try_from(payload.len()).map_err(|_| LevelDatError::TooLarge)?;
        let total_len = LEVEL_DAT_HEADER_SIZE
            .checked_add(payload.len())
            .ok_or(LevelDatError::TooLarge)?;
        if total_len > MAX_LEVEL_DAT_SIZE {
            return Err(LevelDatError::TooLarge);
        }

        let mut output = Vec::with_capacity(total_len);
        output.extend_from_slice(&self.storage_version.to_le_bytes());
        output.extend_from_slice(&payload_len.to_le_bytes());
        output.extend_from_slice(&payload);
        Ok(output)
    }

    pub fn storage_version(&self) -> i32 {
        self.storage_version
    }

    pub fn set_storage_version(&mut self, version: i32) {
        self.storage_version = version;
    }

    pub fn entries(&self) -> &[(String, NbtValue)] {
        &self.data
    }

    pub fn get(&self, key: &str) -> Option<&NbtValue> {
        self.data
            .iter()
            .find_map(|(name, value)| (name == key).then_some(value))
    }

    pub fn get_int(&self, key: &str) -> Option<i32> {
        match self.get(key)? {
            NbtValue::Int(value) => Some(*value),
            _ => None,
        }
    }

    pub fn get_long(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            NbtValue::Long(value) => Some(*value),
            _ => None,
        }
    }

    pub fn get_string(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            NbtValue::String(value) => Some(value),
            _ => None,
        }
    }

    /// Replaces a metadata entry while preserving all unrelated Bedrock fields.
    pub fn set(&mut self, key: impl Into<String>, value: NbtValue) {
        let key = key.into();
        if let Some((_, existing)) = self.data.iter_mut().find(|(name, _)| *name == key) {
            *existing = value;
            return;
        }
        self.data.push((key, value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> LevelDat {
        LevelDat::new(vec![
            ("LevelName".into(), NbtValue::String("Nexora".into())),
            ("RandomSeed".into(), NbtValue::Long(-123456789)),
            ("Generator".into(), NbtValue::Int(1)),
            ("SpawnX".into(), NbtValue::Int(128)),
        ])
    }

    #[test]
    fn encodes_nukkit_level_dat_header_and_nbt_payload() {
        let encoded = sample().encode().unwrap();
        assert_eq!(
            i32::from_le_bytes(encoded[0..4].try_into().unwrap()),
            CURRENT_STORAGE_VERSION
        );
        assert_eq!(
            i32::from_le_bytes(encoded[4..8].try_into().unwrap()) as usize,
            encoded.len() - LEVEL_DAT_HEADER_SIZE
        );
        let decoded = LevelDat::decode(&encoded).unwrap();
        assert_eq!(decoded.get_string("LevelName"), Some("Nexora"));
        assert_eq!(decoded.get_long("RandomSeed"), Some(-123456789));
        assert_eq!(decoded.get_int("Generator"), Some(1));
    }

    #[test]
    fn updates_metadata_without_dropping_unknown_fields() {
        let mut level = sample();
        level.set("SpawnX", NbtValue::Int(-32));
        level.set("CustomWorldOption", NbtValue::String("kept".into()));
        let decoded = LevelDat::decode(&level.encode().unwrap()).unwrap();
        assert_eq!(decoded.get_int("SpawnX"), Some(-32));
        assert_eq!(decoded.get_string("CustomWorldOption"), Some("kept"));
        assert_eq!(decoded.entries().len(), 5);
    }

    #[test]
    fn rejects_truncated_and_inconsistent_headers() {
        assert_eq!(LevelDat::decode(&[10, 0, 0]), Err(LevelDatError::Truncated));
        let mut encoded = sample().encode().unwrap();
        encoded[4..8].copy_from_slice(&0i32.to_le_bytes());
        assert_eq!(
            LevelDat::decode(&encoded),
            Err(LevelDatError::InvalidLength)
        );
    }

    #[test]
    fn rejects_non_empty_root_name() {
        let payload = encode_root("world", &NbtValue::Compound(vec![])).unwrap();
        let mut encoded = Vec::new();
        encoded.extend_from_slice(&CURRENT_STORAGE_VERSION.to_le_bytes());
        encoded.extend_from_slice(&(payload.len() as i32).to_le_bytes());
        encoded.extend_from_slice(&payload);
        assert_eq!(
            LevelDat::decode(&encoded),
            Err(LevelDatError::InvalidRootName)
        );
    }
}
