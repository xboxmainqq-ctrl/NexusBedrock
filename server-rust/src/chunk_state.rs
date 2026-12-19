//! Nukkit-MOT Bedrock chunk finalization state codec (LevelDBConstants/ChunkState).

pub const FINALISATION_NEEDS_INSTATICKING: u8 = 0;
pub const FINALISATION_NEEDS_POPULATION: u8 = 1;
pub const FINALISATION_DONE: u8 = 2;

pub const CURRENT_STORAGE_VERSION: u8 = 10;
pub const CURRENT_LEVEL_CHUNK_VERSION: u8 = 42;
pub const CURRENT_LEVEL_SUBCHUNK_VERSION: u8 = 9;
pub const CURRENT_LEVEL_LEGACY_CHUNK_VERSION: u8 = 7;
pub const CURRENT_LEVEL_BLENDING_VERSION: u8 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkState {
    New,
    Generated,
    Populated,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkStateError {
    UnsupportedValue(u32),
    NewChunkHasNoBedrockFinalizationState,
}

impl std::fmt::Display for ChunkStateError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedValue(value) => {
                write!(
                    formatter,
                    "unsupported Bedrock chunk finalization state: {value}"
                )
            }
            Self::NewChunkHasNoBedrockFinalizationState => {
                formatter.write_str("ungenerated chunks do not have a Bedrock finalization state")
            }
        }
    }
}

impl std::error::Error for ChunkStateError {}

/// Reads the little-endian integer used by Nukkit-MOT; short legacy values are accepted.
pub fn read_finalization_state_value(bytes: Option<&[u8]>) -> Option<u32> {
    let bytes = bytes.filter(|value| !value.is_empty())?;
    if bytes.len() >= 4 {
        Some(u32::from_le_bytes(
            bytes[..4].try_into().expect("four bytes"),
        ))
    } else {
        Some(u32::from(bytes[0]))
    }
}

/// Missing state means FINISHED, matching Bedrock and Nukkit-MOT.
pub fn deserialize_finalization_state(bytes: Option<&[u8]>) -> Result<ChunkState, ChunkStateError> {
    let Some(value) = read_finalization_state_value(bytes) else {
        return Ok(ChunkState::Finished);
    };
    match value {
        value if value == u32::from(FINALISATION_NEEDS_INSTATICKING) => Ok(ChunkState::Generated),
        value if value == u32::from(FINALISATION_NEEDS_POPULATION) => Ok(ChunkState::Populated),
        value if value == u32::from(FINALISATION_DONE) || value == 3 => Ok(ChunkState::Finished),
        other => Err(ChunkStateError::UnsupportedValue(other)),
    }
}

/// Serializes the Bedrock value as a four-byte little-endian integer.
pub fn serialize_finalization_state(state: ChunkState) -> Result<[u8; 4], ChunkStateError> {
    let value = match state {
        ChunkState::New => return Err(ChunkStateError::NewChunkHasNoBedrockFinalizationState),
        ChunkState::Generated => u32::from(FINALISATION_NEEDS_INSTATICKING),
        ChunkState::Populated => u32::from(FINALISATION_NEEDS_POPULATION),
        ChunkState::Finished => u32::from(FINALISATION_DONE),
    };
    Ok(value.to_le_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_finalization_state_defaults_to_finished() {
        assert_eq!(
            deserialize_finalization_state(None),
            Ok(ChunkState::Finished)
        );
        assert_eq!(
            deserialize_finalization_state(Some(&[])),
            Ok(ChunkState::Finished)
        );
    }

    #[test]
    fn decodes_bedrock_finalization_values() {
        assert_eq!(
            deserialize_finalization_state(Some(&[0, 0, 0, 0])),
            Ok(ChunkState::Generated)
        );
        assert_eq!(
            deserialize_finalization_state(Some(&[1, 0, 0, 0])),
            Ok(ChunkState::Populated)
        );
        assert_eq!(
            deserialize_finalization_state(Some(&[2, 0, 0, 0])),
            Ok(ChunkState::Finished)
        );
        assert_eq!(
            deserialize_finalization_state(Some(&[3, 0, 0, 0])),
            Ok(ChunkState::Finished)
        );
    }

    #[test]
    fn accepts_short_legacy_value_and_rejects_unknown_state() {
        assert_eq!(
            deserialize_finalization_state(Some(&[1])),
            Ok(ChunkState::Populated)
        );
        assert_eq!(
            deserialize_finalization_state(Some(&[9, 0, 0, 0])),
            Err(ChunkStateError::UnsupportedValue(9))
        );
    }

    #[test]
    fn encodes_state_as_four_byte_little_endian_integer() {
        assert_eq!(
            serialize_finalization_state(ChunkState::Generated),
            Ok([0, 0, 0, 0])
        );
        assert_eq!(
            serialize_finalization_state(ChunkState::Populated),
            Ok([1, 0, 0, 0])
        );
        assert_eq!(
            serialize_finalization_state(ChunkState::Finished),
            Ok([2, 0, 0, 0])
        );
        assert_eq!(
            serialize_finalization_state(ChunkState::New),
            Err(ChunkStateError::NewChunkHasNoBedrockFinalizationState)
        );
    }
}
