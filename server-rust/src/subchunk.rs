//! Bedrock LevelDB sub-chunk value codec (format version 9).
//!
//! Version 9 stores a layer count, signed section-Y byte, then one persistent
//! palette storage per layer. Runtime IDs are resolved to vanilla NBT states
//! by the caller; runtime IDs are never written to disk.

use crate::nbt::NbtValue;
use crate::palette::{
    decode_disk_storage, encode_disk_storage, PaletteError, PaletteSerializationError,
    PalettedStorage,
};

pub const CURRENT_SUBCHUNK_VERSION: u8 = 9;
pub const MAX_SUBCHUNK_LAYERS: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubChunkError {
    InvalidLayerCount,
    InvalidVersion(u8),
    Truncated,
    TrailingBytes,
    Palette(PaletteSerializationError),
    PaletteDecode(PaletteError),
}

impl std::fmt::Display for SubChunkError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidLayerCount => {
                formatter.write_str("sub-chunk must contain one or two layers")
            }
            Self::InvalidVersion(version) => {
                write!(formatter, "unsupported sub-chunk version {version}")
            }
            Self::Truncated => formatter.write_str("sub-chunk value is truncated"),
            Self::TrailingBytes => formatter.write_str("sub-chunk has trailing bytes"),
            Self::Palette(error) => write!(formatter, "palette serialization failed: {error:?}"),
            Self::PaletteDecode(error) => write!(formatter, "palette decoding failed: {error:?}"),
        }
    }
}

impl std::error::Error for SubChunkError {}

/// Encodes one current-format Bedrock sub-chunk value.
///
/// state_for_runtime must return the vanilla state NBT compound for each runtime ID.
pub fn encode_subchunk_v9<F>(
    section_y: i8,
    layers: &[PalettedStorage],
    mut state_for_runtime: F,
) -> Result<Vec<u8>, SubChunkError>
where
    F: FnMut(usize, u32) -> Option<NbtValue>,
{
    if layers.is_empty() || layers.len() > MAX_SUBCHUNK_LAYERS {
        return Err(SubChunkError::InvalidLayerCount);
    }

    let mut output = Vec::new();
    output.push(CURRENT_SUBCHUNK_VERSION);
    output.push(layers.len() as u8);
    output.push(section_y as u8);

    for (layer_index, storage) in layers.iter().enumerate() {
        let encoded = encode_disk_storage(storage, |runtime_id| {
            state_for_runtime(layer_index, runtime_id)
        })
        .map_err(SubChunkError::Palette)?;
        output.extend_from_slice(&encoded);
    }

    Ok(output)
}

/// Fully decodes a version-9 sub-chunk and maps vanilla palette states to runtime IDs.
pub fn decode_subchunk_v9<F>(
    bytes: &[u8],
    mut runtime_for_state: F,
) -> Result<(i8, Vec<PalettedStorage>), SubChunkError>
where
    F: FnMut(usize, &NbtValue) -> Option<u32>,
{
    let (layer_count, section_y) = decode_subchunk_v9_header(bytes)?;
    let mut offset = 3usize;
    let mut layers = Vec::with_capacity(layer_count);
    for layer_index in 0..layer_count {
        let (storage, consumed) = decode_disk_storage(
            bytes.get(offset..).ok_or(SubChunkError::Truncated)?,
            |state| runtime_for_state(layer_index, state),
        )
        .map_err(SubChunkError::PaletteDecode)?;
        offset = offset
            .checked_add(consumed)
            .ok_or(SubChunkError::Truncated)?;
        layers.push(storage);
    }
    while layers.len() < 2 {
        layers.push(PalettedStorage::new(0));
    }
    Ok((section_y, layers))
}

/// Validates the version-9 envelope and returns its layer count and section Y.
pub fn decode_subchunk_v9_header(bytes: &[u8]) -> Result<(usize, i8), SubChunkError> {
    if bytes.len() < 3 {
        return Err(SubChunkError::Truncated);
    }
    if bytes[0] != CURRENT_SUBCHUNK_VERSION {
        return Err(SubChunkError::InvalidVersion(bytes[0]));
    }
    let layer_count = usize::from(bytes[1]);
    Ok((layer_count, bytes[2] as i8))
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
    fn encodes_v9_header_and_layer_payload() {
        let mut layer = PalettedStorage::new(0);
        layer.set(17, 1).unwrap();
        let encoded = encode_subchunk_v9(-4, &[layer], |_, id| state(id)).unwrap();
        assert_eq!(&encoded[..3], &[9, 1, 0xfc]);
        assert_eq!(decode_subchunk_v9_header(&encoded).unwrap(), (1, -4));
        assert_eq!(encoded[3], 2);
    }

    #[test]
    fn supports_two_layers_and_signed_section_y() {
        let layers = [PalettedStorage::new(0), PalettedStorage::new(0)];
        let encoded = encode_subchunk_v9(-1, &layers, |_, id| state(id)).unwrap();
        assert_eq!(decode_subchunk_v9_header(&encoded).unwrap(), (2, -1));
        assert_eq!(&encoded[..3], &[9, 2, 0xff]);
    }

    #[test]
    fn fully_decodes_v9_layers_and_palette_states() {
        let mut first = PalettedStorage::new(0);
        first.set(23, 5).unwrap();
        let second = PalettedStorage::new(0);
        let encoded = encode_subchunk_v9(-7, &[first, second], |_, id| state(id)).unwrap();
        let (section_y, layers) = decode_subchunk_v9(&encoded, |_, value| {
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
        .unwrap();
        assert_eq!(section_y, -7);
        assert_eq!(layers.len(), 2);
        assert_eq!(layers[0].get(23).unwrap(), 5);
        assert_eq!(layers[1].get(23).unwrap(), 0);
    }

    #[test]
    fn v9_decoder_matches_nukkit_layer_and_trailing_byte_behavior() {
        let disk = encode_disk_storage(&PalettedStorage::new(0), state).unwrap();
        let mut encoded = vec![9, 3, 0];
        for _ in 0..3 {
            encoded.extend_from_slice(&disk);
        }
        encoded.extend_from_slice(&[0xaa, 0xbb]);
        let (_, layers) = decode_subchunk_v9(&encoded, |_, _| Some(0)).unwrap();
        assert_eq!(layers.len(), 3);

        let mut one_layer = vec![9, 1, 0];
        one_layer.extend_from_slice(&disk);
        let (_, layers) = decode_subchunk_v9(&one_layer, |_, _| Some(0)).unwrap();
        assert_eq!(layers.len(), 2);
    }

    #[test]
    fn rejects_trailing_subchunk_bytes() {
        let encoded = encode_subchunk_v9(0, &[PalettedStorage::new(0)], |_, id| state(id)).unwrap();
        let mut corrupted = encoded;
        corrupted.push(0);
        assert_eq!(
            decode_subchunk_v9(&corrupted, |_, _| Some(0)).unwrap_err(),
            SubChunkError::TrailingBytes
        );
    }

    #[test]
    fn rejects_invalid_layer_count_and_version() {
        assert_eq!(
            encode_subchunk_v9(0, &[], |_, id| state(id)).unwrap_err(),
            SubChunkError::InvalidLayerCount
        );
        assert_eq!(
            decode_subchunk_v9_header(&[8, 1, 0]).unwrap_err(),
            SubChunkError::InvalidVersion(8)
        );
        assert_eq!(decode_subchunk_v9_header(&[9, 3, 0]).unwrap(), (3, 0));
    }
}

/// Decodes the legacy sub-chunk versions supported by Nukkit-MOT.
///
/// Version 1 stores a persistent block-state palette; versions 0 and 2 through 7
/// store the pre-palette block ID and metadata arrays. Version 8 adds palettes, and
/// version 9 also embeds section Y.
pub fn decode_subchunk_compatible<F, L>(
    bytes: &[u8],
    fallback_section_y: i8,
    mut runtime_for_state: F,
    mut runtime_for_legacy: L,
) -> Result<(i8, Vec<PalettedStorage>), SubChunkError>
where
    F: FnMut(usize, &NbtValue) -> Option<u32>,
    L: FnMut(u16, u8) -> u32,
{
    let version = *bytes.first().ok_or(SubChunkError::Truncated)?;
    let payload = &bytes[1..];
    match version {
        1 => {
            let (storage, consumed) =
                decode_disk_storage(payload, |state| runtime_for_state(0, state))
                    .map_err(SubChunkError::PaletteDecode)?;
            // Nukkit-MOT reads the palette and leaves any remaining bytes untouched.
            let _ = consumed;
            Ok((fallback_section_y, vec![storage, PalettedStorage::new(0)]))
        }
        0 | 2..=7 => {
            if payload.len() < 6144 {
                return Err(SubChunkError::Truncated);
            }
            let block_ids = &payload[..4096];
            let block_data = &payload[4096..6144];
            let mut storage = PalettedStorage::new(0);
            for index in 0..4096 {
                let packed = block_data[index >> 1];
                let metadata = if index & 1 == 0 {
                    packed & 0x0f
                } else {
                    packed >> 4
                };
                storage
                    .set(
                        index,
                        runtime_for_legacy(u16::from(block_ids[index]), metadata),
                    )
                    .map_err(|_| SubChunkError::InvalidLayerCount)?;
            }
            // Nukkit-MOT skips 4096 light bytes when present and ignores any remainder.
            Ok((fallback_section_y, vec![storage, PalettedStorage::new(0)]))
        }
        8 | 9 => {
            let has_section_y = version == 9;
            let header_len = if has_section_y { 2 } else { 1 };
            if payload.len() < header_len {
                return Err(SubChunkError::Truncated);
            }
            let layer_count = usize::from(payload[0]);
            // Nukkit-MOT allocates max(layer_count, 2) and reads every declared layer.
            // Nukkit-MOT's V9 serializer reads this byte but deliberately ignores it;
            // the subchunk key supplies the authoritative section Y.
            let section_y = fallback_section_y;
            let mut offset = header_len;
            let mut layers = Vec::with_capacity(layer_count.max(2));
            for layer_index in 0..layer_count {
                let (storage, consumed) = decode_disk_storage(
                    payload.get(offset..).ok_or(SubChunkError::Truncated)?,
                    |state| runtime_for_state(layer_index, state),
                )
                .map_err(SubChunkError::PaletteDecode)?;
                offset = offset
                    .checked_add(consumed)
                    .ok_or(SubChunkError::Truncated)?;
                layers.push(storage);
            }
            // The Nukkit-MOT V8/V9 readers do not require the buffer to be exhausted.
            while layers.len() < 2 {
                layers.push(PalettedStorage::new(0));
            }
            Ok((section_y, layers))
        }
        other => Err(SubChunkError::InvalidVersion(other)),
    }
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;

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
    fn decodes_legacy_numeric_block_arrays_for_versions_zero_and_two_through_seven() {
        for version in [0, 2, 3, 4, 5, 6, 7] {
            let mut bytes = vec![version];
            let mut ids = [0u8; 4096];
            let mut metadata = [0u8; 2048];
            ids[19] = 5;
            metadata[19 >> 1] = 0x30;
            bytes.extend_from_slice(&ids);
            bytes.extend_from_slice(&metadata);

            let (section_y, layers) = decode_subchunk_compatible(
                &bytes,
                -2,
                |_, _| None,
                |id, data| u32::from(id) * 16 + u32::from(data),
            )
            .unwrap();
            assert_eq!(section_y, -2);
            assert_eq!(layers[0].get(19).unwrap(), 83);
            assert_eq!(layers[1].get(19).unwrap(), 0);
        }
    }

    #[test]
    fn legacy_numeric_format_ignores_optional_light_payload() {
        let mut bytes = vec![7];
        bytes.extend_from_slice(&[0; 4096]);
        bytes.extend_from_slice(&[0; 2048]);
        bytes.extend_from_slice(&[0; 4096]);

        let (_, layers) = decode_subchunk_compatible(
            &bytes,
            0,
            |_, _| None,
            |id, data| u32::from(id) * 16 + u32::from(data),
        )
        .unwrap();
        assert_eq!(layers.len(), 2);
    }

    #[test]
    fn palette_versions_accept_more_than_two_layers_like_nukkit() {
        let disk = encode_disk_storage(&PalettedStorage::new(0), state).unwrap();
        for version in [8, 9] {
            let mut bytes = vec![version, 3];
            if version == 9 {
                bytes.push(0);
            }
            for _ in 0..3 {
                bytes.extend_from_slice(&disk);
            }
            let (_, layers) =
                decode_subchunk_compatible(&bytes, 0, |_, _| Some(0), |_, _| 0).unwrap();
            assert_eq!(layers.len(), 3);
        }
    }

    #[test]
    fn palette_versions_ignore_trailing_bytes_like_nukkit() {
        let disk = encode_disk_storage(&PalettedStorage::new(0), state).unwrap();
        for version in [1, 8, 9] {
            let mut bytes = vec![version];
            if version == 8 {
                bytes.push(1);
            } else if version == 9 {
                bytes.extend_from_slice(&[1, 0]);
            }
            bytes.extend_from_slice(&disk);
            bytes.extend_from_slice(&[0xaa, 0xbb]);
            assert!(decode_subchunk_compatible(&bytes, 0, |_, _| Some(0), |_, _| 0).is_ok());
        }
    }

    #[test]
    fn decodes_palette_formats_one_eight_and_nine() {
        let disk = encode_disk_storage(&PalettedStorage::new(0), state).unwrap();

        let mut v1 = vec![1];
        v1.extend_from_slice(&disk);
        assert_eq!(
            decode_subchunk_compatible(&v1, -3, |_, _| Some(0), |_, _| 0)
                .unwrap()
                .0,
            -3
        );

        let mut v8 = vec![8, 1];
        v8.extend_from_slice(&disk);
        assert_eq!(
            decode_subchunk_compatible(&v8, -4, |_, _| Some(0), |_, _| 0)
                .unwrap()
                .0,
            -4
        );

        let mut v9 = vec![9, 1, 0xfd];
        v9.extend_from_slice(&disk);
        assert_eq!(
            decode_subchunk_compatible(&v9, 0, |_, _| Some(0), |_, _| 0)
                .unwrap()
                .0,
            0
        );
    }
}
