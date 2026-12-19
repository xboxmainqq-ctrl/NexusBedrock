//! Bedrock LevelDB key layout, ported from Nukkit-MOT LevelDBKey.
//! This encodes database keys only; chunk values still need Bedrock NBT/palette codecs.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BedrockKeyType {
    Data3d = b'+',
    Version = b',',
    Data2d = b'-',
    Data2dLegacy = b'.',
    SubChunk = b'/',
    LegacyTerrain = b'0',
    BlockEntities = b'1',
    Entities = b'2',
    PendingTicks = b'3',
    BlockExtraData = b'4',
    BiomeState = b'5',
    StateFinalization = b'6',
    ConversionData = b'7',
    BorderBlocks = b'8',
    HardcodedSpawners = b'9',
    RandomTicks = b':',
    Checksums = b';',
    GenerationSeed = b'<',
    GeneratedPreCavesAndCliffsBlending = b'=',
    BlendingBiomeHeight = b'>',
    MetadataHash = b'?',
    BlendingData = b'@',
    ActorDigestVersion = b'A',
    Flags = b'f',
    VersionOld = b'v',
}

impl BedrockKeyType {
    pub const fn code(self) -> u8 {
        self as u8
    }
}

/// Encodes the standard Overworld key: X LE, Z LE, key type, optional section Y.
pub fn chunk_key(x: i32, z: i32, kind: BedrockKeyType) -> [u8; 9] {
    let mut key = [0; 9];
    key[0..4].copy_from_slice(&x.to_le_bytes());
    key[4..8].copy_from_slice(&z.to_le_bytes());
    key[8] = kind.code();
    key
}

/// Encodes a Bedrock sub-chunk key. Section Y is the final signed byte.
pub fn sub_chunk_key(x: i32, z: i32, section_y: i8) -> [u8; 10] {
    let mut key = [0; 10];
    key[..9].copy_from_slice(&chunk_key(x, z, BedrockKeyType::SubChunk));
    key[9] = section_y as u8;
    key
}

/// Encodes a key for a non-Overworld dimension (dimension ID is LE i32).
pub fn dimension_chunk_key(x: i32, z: i32, dimension: i32, kind: BedrockKeyType) -> [u8; 13] {
    let mut key = [0; 13];
    key[..8].copy_from_slice(&chunk_coordinates(x, z));
    key[8..12].copy_from_slice(&dimension.to_le_bytes());
    key[12] = kind.code();
    key
}

/// Encodes a non-Overworld sub-chunk key.
pub fn dimension_sub_chunk_key(x: i32, z: i32, dimension: i32, section_y: i8) -> [u8; 14] {
    let mut key = [0; 14];
    key[..13].copy_from_slice(&dimension_chunk_key(
        x,
        z,
        dimension,
        BedrockKeyType::SubChunk,
    ));
    key[13] = section_y as u8;
    key
}

fn chunk_coordinates(x: i32, z: i32) -> [u8; 8] {
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&x.to_le_bytes());
    bytes[4..].copy_from_slice(&z.to_le_bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_nukkit_mot_overworld_key_layout() {
        assert_eq!(
            chunk_key(-2, 300, BedrockKeyType::Version),
            [0xfe, 0xff, 0xff, 0xff, 0x2c, 0x01, 0x00, 0x00, b',']
        );
    }

    #[test]
    fn encodes_signed_sub_chunk_y_as_final_byte() {
        let key = sub_chunk_key(1, -1, -4);
        assert_eq!(&key[..8], &[1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
        assert_eq!(key[8], b'/');
        assert_eq!(key[9], 0xfc);
    }

    #[test]
    fn encodes_dimension_before_key_type() {
        let key = dimension_chunk_key(2, 3, 1, BedrockKeyType::Data3d);
        assert_eq!(&key[..8], &[2, 0, 0, 0, 3, 0, 0, 0]);
        assert_eq!(&key[8..12], &[1, 0, 0, 0]);
        assert_eq!(key[12], b'+');
    }

    #[test]
    fn dimension_sub_chunk_has_fourteen_bytes() {
        let key = dimension_sub_chunk_key(0, 0, 2, -1);
        assert_eq!(key.len(), 14);
        assert_eq!(key[12], b'/');
        assert_eq!(key[13], 0xff);
    }
}


/// Bedrock modern actor storage prefixes used by Nukkit-MOT.
pub const ACTOR_PREFIX: &[u8] = b"actorprefix";
pub const DIGP_PREFIX: &[u8] = b"digp";

/// Builds the modern actor record key: "actorprefix" followed by its 8-byte ID.
pub fn actor_record_key(storage_key: &[u8; 8]) -> Vec<u8> {
    let mut key = Vec::with_capacity(ACTOR_PREFIX.len() + storage_key.len());
    key.extend_from_slice(ACTOR_PREFIX);
    key.extend_from_slice(storage_key);
    key
}

/// Builds the per-chunk actor digest key: "digp", X/Z little-endian, optional dimension.
pub fn actor_digest_key(x: i32, z: i32, dimension: i32) -> Vec<u8> {
    let mut key = Vec::with_capacity(DIGP_PREFIX.len() + 12);
    key.extend_from_slice(DIGP_PREFIX);
    key.extend_from_slice(&x.to_le_bytes());
    key.extend_from_slice(&z.to_le_bytes());
    if dimension != 0 {
        key.extend_from_slice(&dimension.to_le_bytes());
    }
    key
}

/// Converts a Bedrock UniqueID to Nukkit-MOT's modern 8-byte actor storage key.
pub fn actor_storage_key(unique_entity_id: i64) -> [u8; 8] {
    let storage_key = 0x1_0000_0000u64
        .wrapping_add((unique_entity_id as u64) ^ 0xffff_ffff_0000_0000);
    storage_key.to_be_bytes()
}
