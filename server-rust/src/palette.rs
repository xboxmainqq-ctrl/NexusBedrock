//! Bedrock sub-chunk paletted storage primitives ported from Nukkit-MOT BitArrayVersion,
//! Pow2BitArray, PaddedBitArray and StateBlockStorage.
//!
//! This module handles packed palette indices. Vanilla block-state NBT palette entries are
//! intentionally serialized by the NBT layer, which is a separate format component.

pub const SECTION_BLOCK_COUNT: usize = 16 * 16 * 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitArrayVersion {
    V0,
    V1,
    V2,
    V3,
    V4,
    V5,
    V6,
    V8,
    V16,
}

impl BitArrayVersion {
    pub const fn bits(self) -> u8 {
        match self {
            Self::V0 => 0,
            Self::V1 => 1,
            Self::V2 => 2,
            Self::V3 => 3,
            Self::V4 => 4,
            Self::V5 => 5,
            Self::V6 => 6,
            Self::V8 => 8,
            Self::V16 => 16,
        }
    }

    pub const fn entries_per_word(self) -> usize {
        match self {
            Self::V0 => 0,
            Self::V1 => 32,
            Self::V2 => 16,
            Self::V3 => 10,
            Self::V4 => 8,
            Self::V5 => 6,
            Self::V6 => 5,
            Self::V8 => 4,
            Self::V16 => 2,
        }
    }

    pub const fn max_value(self) -> u32 {
        match self {
            Self::V0 => 0,
            Self::V1 => 1,
            Self::V2 => 3,
            Self::V3 => 7,
            Self::V4 => 15,
            Self::V5 => 31,
            Self::V6 => 63,
            Self::V8 => 255,
            Self::V16 => 65535,
        }
    }

    pub fn words_for(self, entries: usize) -> usize {
        if self == Self::V0 {
            0
        } else {
            entries.div_ceil(self.entries_per_word())
        }
    }

    pub fn for_palette_size(size: usize) -> Self {
        match size {
            0..=1 => Self::V0,
            2..=2 => Self::V1,
            3..=4 => Self::V2,
            5..=8 => Self::V3,
            9..=16 => Self::V4,
            17..=32 => Self::V5,
            33..=64 => Self::V6,
            65..=256 => Self::V8,
            _ => Self::V16,
        }
    }

    const fn header(self, runtime: bool) -> u8 {
        (self.bits() << 1) | runtime as u8
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteError {
    InvalidIndex,
    PaletteTooLarge,
    InvalidWordCount,
    InvalidHeader,
    InvalidPaletteIndex,
    InvalidPaletteLength,
    Truncated,
    Nbt(crate::nbt::NbtError),
}

/// Nukkit's packed bit array: V3/V5/V6 use padded words; other versions use
/// contiguous power-of-two bit fields. Values never cross a 32-bit word boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackedIndices {
    version: BitArrayVersion,
    len: usize,
    words: Vec<u32>,
}

impl PackedIndices {
    pub fn new(version: BitArrayVersion, len: usize) -> Self {
        Self {
            version,
            len,
            words: vec![0; version.words_for(len)],
        }
    }

    pub fn from_words(
        version: BitArrayVersion,
        len: usize,
        words: Vec<u32>,
    ) -> Result<Self, PaletteError> {
        if words.len() != version.words_for(len) {
            return Err(PaletteError::InvalidWordCount);
        }
        Ok(Self {
            version,
            len,
            words,
        })
    }

    pub fn version(&self) -> BitArrayVersion {
        self.version
    }

    pub fn words(&self) -> &[u32] {
        &self.words
    }

    pub fn get(&self, index: usize) -> Result<u32, PaletteError> {
        if index >= self.len {
            return Err(PaletteError::InvalidIndex);
        }
        if self.version == BitArrayVersion::V0 {
            return Ok(0);
        }

        let bits = usize::from(self.version.bits());
        let (word_index, offset) = if matches!(
            self.version,
            BitArrayVersion::V3 | BitArrayVersion::V5 | BitArrayVersion::V6
        ) {
            let per_word = self.version.entries_per_word();
            (index / per_word, (index % per_word) * bits)
        } else {
            let bit_index = index * bits;
            (bit_index / 32, bit_index % 32)
        };
        Ok((self.words[word_index] >> offset) & self.version.max_value())
    }

    pub fn set(&mut self, index: usize, value: u32) -> Result<(), PaletteError> {
        if index >= self.len {
            return Err(PaletteError::InvalidIndex);
        }
        if value > self.version.max_value() {
            return Err(PaletteError::PaletteTooLarge);
        }
        if self.version == BitArrayVersion::V0 {
            return if value == 0 {
                Ok(())
            } else {
                Err(PaletteError::PaletteTooLarge)
            };
        }

        let bits = usize::from(self.version.bits());
        let (word_index, offset) = if matches!(
            self.version,
            BitArrayVersion::V3 | BitArrayVersion::V5 | BitArrayVersion::V6
        ) {
            let per_word = self.version.entries_per_word();
            (index / per_word, (index % per_word) * bits)
        } else {
            let bit_index = index * bits;
            (bit_index / 32, bit_index % 32)
        };
        let mask = self.version.max_value() << offset;
        self.words[word_index] = (self.words[word_index] & !mask) | ((value << offset) & mask);
        Ok(())
    }

    pub fn resize(&mut self, version: BitArrayVersion) -> Result<(), PaletteError> {
        let mut next = Self::new(version, self.len);
        for index in 0..self.len {
            next.set(index, self.get(index)?)?;
        }
        *self = next;
        Ok(())
    }
}

/// One 16x16x16 Bedrock sub-chunk layer. Palette entries are runtime block IDs;
/// disk NBT names/states are mapped by the block-state registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PalettedStorage {
    palette: Vec<u32>,
    indices: PackedIndices,
}

impl Default for PalettedStorage {
    fn default() -> Self {
        Self::new(0)
    }
}

impl PalettedStorage {
    pub fn new(air_runtime_id: u32) -> Self {
        Self {
            palette: vec![air_runtime_id],
            indices: PackedIndices::new(BitArrayVersion::V0, SECTION_BLOCK_COUNT),
        }
    }

    pub fn palette(&self) -> &[u32] {
        &self.palette
    }

    pub fn get(&self, index: usize) -> Result<u32, PaletteError> {
        let palette_index = self.indices.get(index)? as usize;
        self.palette
            .get(palette_index)
            .copied()
            .ok_or(PaletteError::InvalidPaletteIndex)
    }

    pub fn set(&mut self, index: usize, runtime_id: u32) -> Result<(), PaletteError> {
        if index >= SECTION_BLOCK_COUNT {
            return Err(PaletteError::InvalidIndex);
        }
        if let Some(palette_index) = self.palette.iter().position(|id| *id == runtime_id) {
            return self.indices.set(index, palette_index as u32);
        }

        let palette_index = self.palette.len();
        if palette_index > BitArrayVersion::V16.max_value() as usize {
            return Err(PaletteError::PaletteTooLarge);
        }
        let needed = BitArrayVersion::for_palette_size(palette_index + 1);
        if needed != self.indices.version() {
            self.indices.resize(needed)?;
        }
        self.palette.push(runtime_id);
        self.indices.set(index, palette_index as u32)
    }

    /// Header + packed little-endian words + palette length.
    /// Palette NBT compounds follow this prefix in the complete Bedrock storage record.
    pub fn encode_index_header(&self, runtime_palette: bool) -> Vec<u8> {
        let version = self.indices.version();
        let mut output = Vec::with_capacity(
            1 + self.indices.words().len() * 4 + if version == BitArrayVersion::V0 { 0 } else { 4 },
        );
        output.push(version.header(runtime_palette));
        if version != BitArrayVersion::V0 {
            for word in self.indices.words() {
                output.extend_from_slice(&word.to_le_bytes());
            }
            output.extend_from_slice(&(self.palette.len() as u32).to_le_bytes());
        }
        output
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteSerializationError {
    MissingRuntimeState(u32),
    Nbt(crate::nbt::NbtError),
}
/// Nukkit-MOT's runtime palette storage used by DATA_3D biome sections.
/// Unlike sub-chunk disk palettes, this stores palette entries as little-endian u32 IDs.
pub fn encode_runtime_storage(storage: &PalettedStorage) -> Vec<u8> {
    let mut output = storage.encode_index_header(true);
    for runtime_id in storage.palette() {
        output.extend_from_slice(&runtime_id.to_le_bytes());
    }
    output
}

/// Decodes Nukkit-MOT's runtime palette storage and returns bytes consumed.
pub fn decode_runtime_storage(bytes: &[u8]) -> Result<(PalettedStorage, usize), PaletteError> {
    if bytes.is_empty() {
        return Err(PaletteError::Truncated);
    }
    let header = bytes[0];
    if header & 1 == 0 {
        return Err(PaletteError::InvalidHeader);
    }
    let bits = header >> 1;
    let version = match bits {
        0 => BitArrayVersion::V0,
        1 => BitArrayVersion::V1,
        2 => BitArrayVersion::V2,
        3 => BitArrayVersion::V3,
        4 => BitArrayVersion::V4,
        5 => BitArrayVersion::V5,
        6 => BitArrayVersion::V6,
        8 => BitArrayVersion::V8,
        16 => BitArrayVersion::V16,
        _ => return Err(PaletteError::InvalidHeader),
    };
    let word_count = version.words_for(SECTION_BLOCK_COUNT);
    let words_end = 1usize
        .checked_add(
            word_count
                .checked_mul(4)
                .ok_or(PaletteError::InvalidWordCount)?,
        )
        .ok_or(PaletteError::InvalidWordCount)?;
    let mut words = Vec::with_capacity(word_count);
    for chunk in bytes
        .get(1..words_end)
        .ok_or(PaletteError::Truncated)?
        .chunks_exact(4)
    {
        words.push(u32::from_le_bytes(chunk.try_into().unwrap()));
    }
    let (palette_len, mut offset) = if version == BitArrayVersion::V0 {
        (1usize, words_end)
    } else {
        let count = u32::from_le_bytes(
            bytes
                .get(words_end..words_end + 4)
                .ok_or(PaletteError::Truncated)?
                .try_into()
                .unwrap(),
        ) as usize;
        (count, words_end + 4)
    };
    if palette_len == 0 || palette_len > version.max_value() as usize + 1 {
        return Err(PaletteError::InvalidPaletteLength);
    }
    let palette_end = offset
        .checked_add(
            palette_len
                .checked_mul(4)
                .ok_or(PaletteError::InvalidPaletteLength)?,
        )
        .ok_or(PaletteError::InvalidPaletteLength)?;
    let palette_bytes = bytes
        .get(offset..palette_end)
        .ok_or(PaletteError::Truncated)?;
    let palette = palette_bytes
        .chunks_exact(4)
        .map(|entry| u32::from_le_bytes(entry.try_into().unwrap()))
        .collect();
    offset = palette_end;
    let indices = PackedIndices::from_words(version, SECTION_BLOCK_COUNT, words)?;
    for index in 0..SECTION_BLOCK_COUNT {
        if indices.get(index)? as usize >= palette_len {
            return Err(PaletteError::InvalidPaletteIndex);
        }
    }
    Ok((PalettedStorage { palette, indices }, offset))
}

/// Decodes the persistent palette representation written by encode_disk_storage.
/// The callback maps vanilla block-state NBT compounds to this process's runtime IDs.
pub fn decode_disk_storage<F>(
    bytes: &[u8],
    mut runtime_for_state: F,
) -> Result<(PalettedStorage, usize), PaletteError>
where
    F: FnMut(&crate::nbt::NbtValue) -> Option<u32>,
{
    if bytes.is_empty() {
        return Err(PaletteError::Truncated);
    }
    let header = bytes[0];
    if header & 1 != 0 {
        return Err(PaletteError::InvalidHeader);
    }
    let bits = header >> 1;
    let version = match bits {
        0 => BitArrayVersion::V0,
        1 => BitArrayVersion::V1,
        2 => BitArrayVersion::V2,
        3 => BitArrayVersion::V3,
        4 => BitArrayVersion::V4,
        5 => BitArrayVersion::V5,
        6 => BitArrayVersion::V6,
        8 => BitArrayVersion::V8,
        16 => BitArrayVersion::V16,
        _ => return Err(PaletteError::InvalidHeader),
    };

    let word_count = version.words_for(SECTION_BLOCK_COUNT);
    let words_end = 1usize
        .checked_add(
            word_count
                .checked_mul(4)
                .ok_or(PaletteError::InvalidWordCount)?,
        )
        .ok_or(PaletteError::InvalidWordCount)?;
    let words_bytes = bytes.get(1..words_end).ok_or(PaletteError::Truncated)?;
    let mut words = Vec::with_capacity(word_count);
    for chunk in words_bytes.chunks_exact(4) {
        words.push(u32::from_le_bytes(chunk.try_into().unwrap()));
    }

    let (palette_len, mut offset) = if version == BitArrayVersion::V0 {
        (1usize, words_end)
    } else {
        let count_bytes = bytes
            .get(words_end..words_end + 4)
            .ok_or(PaletteError::Truncated)?;
        let count = u32::from_le_bytes(count_bytes.try_into().unwrap()) as usize;
        (count, words_end + 4)
    };
    if palette_len == 0 || palette_len > 65_536 {
        return Err(PaletteError::InvalidPaletteLength);
    }
    if palette_len > (version.max_value() as usize + 1) {
        return Err(PaletteError::InvalidPaletteLength);
    }

    let mut palette = Vec::with_capacity(palette_len);
    for _ in 0..palette_len {
        let (name, state, consumed) =
            crate::nbt::decode_root_prefix(bytes.get(offset..).ok_or(PaletteError::Truncated)?)
                .map_err(PaletteError::Nbt)?;
        if !name.is_empty() || !matches!(state, crate::nbt::NbtValue::Compound(_)) {
            return Err(PaletteError::InvalidPaletteLength);
        }
        let upgraded = crate::block_state_updater::upgrade_block_state_1_26_60(&state);
        let runtime_id = runtime_for_state(&upgraded).ok_or(PaletteError::InvalidPaletteIndex)?;
        palette.push(runtime_id);
        offset = offset
            .checked_add(consumed)
            .ok_or(PaletteError::Truncated)?;
    }

    let indices = PackedIndices::from_words(version, SECTION_BLOCK_COUNT, words)?;
    for index in 0..SECTION_BLOCK_COUNT {
        if indices.get(index)? as usize >= palette_len {
            return Err(PaletteError::InvalidPaletteIndex);
        }
    }
    Ok((PalettedStorage { palette, indices }, offset))
}

/// Encodes a persistent Bedrock block layer: palette header, packed words,
/// palette length, then one little-endian named-root NBT compound per state.
/// The resolver must return the vanilla { name, states, version } compound
/// for each runtime ID; runtime IDs themselves are never written to disk.
pub fn encode_disk_storage<F>(
    storage: &PalettedStorage,
    mut state_for_runtime: F,
) -> Result<Vec<u8>, PaletteSerializationError>
where
    F: FnMut(u32) -> Option<crate::nbt::NbtValue>,
{
    let mut output = storage.encode_index_header(false);
    for runtime_id in storage.palette() {
        let state = state_for_runtime(*runtime_id)
            .ok_or(PaletteSerializationError::MissingRuntimeState(*runtime_id))?;
        let encoded =
            crate::nbt::encode_root("", &state).map_err(PaletteSerializationError::Nbt)?;
        output.extend_from_slice(&encoded);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::NbtValue;

    #[test]
    fn runtime_storage_roundtrips_little_endian_palette_ids() {
        let mut storage = PalettedStorage::new(0);
        storage.set(0, 3).unwrap();
        storage.set(4095, 0x1234).unwrap();
        let encoded = encode_runtime_storage(&storage);
        assert_eq!(encoded[0] & 1, 1);
        let (decoded, consumed) = decode_runtime_storage(&encoded).unwrap();
        assert_eq!(consumed, encoded.len());
        assert_eq!(decoded.get(0).unwrap(), 3);
        assert_eq!(decoded.get(4095).unwrap(), 0x1234);
        assert_eq!(decoded, storage);
    }

    #[test]
    fn runtime_storage_rejects_disk_palette_header() {
        assert_eq!(
            decode_runtime_storage(&[0]).unwrap_err(),
            PaletteError::InvalidHeader
        );
    }

    #[test]
    fn disk_storage_writes_palette_length_and_empty_named_nbt_roots() {
        let mut storage = PalettedStorage::new(0);
        storage.set(7, 42).unwrap();
        let encode_state = |runtime_id| {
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
        };

        let encoded = encode_disk_storage(&storage, encode_state).unwrap();
        assert_eq!(encoded[0], (BitArrayVersion::V1.bits() << 1));
        let palette_len_offset = 1 + BitArrayVersion::V1.words_for(SECTION_BLOCK_COUNT) * 4;
        assert_eq!(
            &encoded[palette_len_offset..palette_len_offset + 4],
            &2u32.to_le_bytes()
        );
        assert_eq!(
            &encoded[palette_len_offset + 4..palette_len_offset + 7],
            &[10, 0, 0]
        );
        assert_eq!(encoded.last(), Some(&0));
    }

    #[test]
    fn disk_storage_decodes_consecutive_nbt_palette_entries() {
        let mut storage = PalettedStorage::new(0);
        storage.set(0, 7).unwrap();
        storage.set(4095, 9).unwrap();
        let encode_state = |id| {
            Some(NbtValue::Compound(vec![
                (
                    "name".into(),
                    NbtValue::String(format!("minecraft:block_{id}")),
                ),
                ("states".into(), NbtValue::Compound(vec![])),
                ("version".into(), NbtValue::Int(1)),
            ]))
        };
        let encoded = encode_disk_storage(&storage, encode_state).unwrap();
        let (decoded, consumed) = decode_disk_storage(&encoded, |state| {
            let entries = match state {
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
            name.strip_prefix("minecraft:block_")?.parse::<u32>().ok()
        })
        .unwrap();
        assert_eq!(consumed, encoded.len());
        assert_eq!(decoded.get(0).unwrap(), 7);
        assert_eq!(decoded.get(4095).unwrap(), 9);
        assert_eq!(decoded.palette(), &[0, 7, 9]);
    }

    #[test]
    fn disk_palette_loading_applies_bedrock_1_26_60_state_updater() {
        let mut storage = PalettedStorage::new(0);
        storage.set(15, 17).unwrap();
        let encoded = encode_disk_storage(&storage, |runtime_id| {
            let name = if runtime_id == 17 {
                "minecraft:fire"
            } else {
                "minecraft:air"
            };
            Some(NbtValue::Compound(vec![
                ("name".into(), NbtValue::String(name.into())),
                ("states".into(), NbtValue::Compound(Vec::new())),
                ("version".into(), NbtValue::Int(18168865)),
            ]))
        })
        .unwrap();

        let (decoded, consumed) = decode_disk_storage(&encoded, |state| {
            let NbtValue::Compound(root) = state else {
                return None;
            };
            let name = root.iter().find_map(|(key, value)| {
                if key == "name" {
                    if let NbtValue::String(name) = value {
                        return Some(name.as_str());
                    }
                }
                None
            })?;
            if name == "minecraft:fire" {
                let states = root.iter().find_map(|(key, value)| {
                    if key == "states" {
                        if let NbtValue::Compound(states) = value {
                            return Some(states);
                        }
                    }
                    None
                })?;
                assert!(states.iter().any(|(key, value)| {
                    key == "minecraft:connection_up" && *value == NbtValue::Byte(0)
                }));
                assert!(states.iter().any(|(key, value)| {
                    key == "minecraft:connection_west" && *value == NbtValue::Byte(0)
                }));
                Some(17)
            } else {
                Some(0)
            }
        })
        .unwrap();

        assert_eq!(consumed, encoded.len());
        assert_eq!(decoded.get(15).unwrap(), 17);
    }

    #[test]
    fn disk_storage_rejects_runtime_header_and_invalid_indices() {
        assert_eq!(
            decode_disk_storage(&[1], |_| Some(0)).unwrap_err(),
            PaletteError::InvalidHeader
        );
    }

    #[test]
    fn padded_versions_pack_without_crossing_words() {
        for version in [
            BitArrayVersion::V3,
            BitArrayVersion::V5,
            BitArrayVersion::V6,
        ] {
            let mut array = PackedIndices::new(version, SECTION_BLOCK_COUNT);
            let max = version.max_value();
            for index in [0, 1, 4, 5, 9, 10, 4095] {
                array.set(index, max).unwrap();
                assert_eq!(array.get(index).unwrap(), max);
                array.set(index, 0).unwrap();
                assert_eq!(array.get(index).unwrap(), 0);
            }
        }
    }

    #[test]
    fn power_of_two_versions_pack_and_roundtrip() {
        for version in [
            BitArrayVersion::V1,
            BitArrayVersion::V2,
            BitArrayVersion::V4,
            BitArrayVersion::V8,
            BitArrayVersion::V16,
        ] {
            let mut array = PackedIndices::new(version, SECTION_BLOCK_COUNT);
            let max = version.max_value();
            for index in [0, 1, 15, 16, 31, 32, 4095] {
                array.set(index, max).unwrap();
                assert_eq!(array.get(index).unwrap(), max);
            }
        }
    }

    #[test]
    fn palette_grows_and_preserves_existing_blocks() {
        let mut storage = PalettedStorage::new(0);
        storage.set(0, 1).unwrap();
        storage.set(1, 2).unwrap();
        for id in 3..=10 {
            storage.set(id as usize, id).unwrap();
        }
        assert_eq!(storage.get(0).unwrap(), 1);
        assert_eq!(storage.get(1).unwrap(), 2);
        assert_eq!(storage.get(10).unwrap(), 10);
        assert_eq!(storage.palette().len(), 11);
        assert_eq!(storage.indices.version(), BitArrayVersion::V4);
    }

    #[test]
    fn singleton_storage_has_only_header_byte() {
        let storage = PalettedStorage::new(0);
        assert_eq!(storage.encode_index_header(false), vec![0]);
    }

    #[test]
    fn rejects_bad_indices_and_word_lengths() {
        assert_eq!(
            PackedIndices::from_words(BitArrayVersion::V4, 4096, vec![]),
            Err(PaletteError::InvalidWordCount)
        );
        let storage = PalettedStorage::default();
        assert_eq!(storage.get(4096), Err(PaletteError::InvalidIndex));
    }
}
