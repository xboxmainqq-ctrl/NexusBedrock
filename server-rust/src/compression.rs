//! Bedrock network-batch compression for the 1.26.60 protocol target.
//!
//! The first byte identifies the compression algorithm: 0 = zlib,
//! 1 = Snappy, and 255 = no compression. This module currently implements
//! zlib and uncompressed batches; Snappy is rejected explicitly.

use std::io::{Read, Write};

use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};

pub const ALGORITHM_ZLIB: u8 = 0;
pub const ALGORITHM_SNAPPY: u8 = 1;
pub const ALGORITHM_NONE: u8 = 0xff;
pub const MAX_BATCH_SIZE: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompressionError {
    EmptyInput,
    PayloadTooLarge,
    UnsupportedAlgorithm(u8),
    InvalidCompressedData,
}

impl std::fmt::Display for CompressionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "compressed Bedrock batch is missing its algorithm byte"),
            Self::PayloadTooLarge => write!(f, "Bedrock batch exceeds the 8 MiB limit"),
            Self::UnsupportedAlgorithm(id) => {
                write!(f, "unsupported Bedrock compression algorithm {id}")
            }
            Self::InvalidCompressedData => write!(f, "invalid zlib-compressed Bedrock batch"),
        }
    }
}

impl std::error::Error for CompressionError {}

/// Encode a batch using zlib when it meets a non-zero compression threshold.
/// A threshold of zero disables compression, matching NetworkSettingsPacket.
pub fn encode_batch(
    payload: &[u8],
    compression_threshold: u16,
) -> Result<Vec<u8>, CompressionError> {
    if payload.len() > MAX_BATCH_SIZE {
        return Err(CompressionError::PayloadTooLarge);
    }

    if compression_threshold == 0 || payload.len() < usize::from(compression_threshold) {
        let mut output = Vec::with_capacity(payload.len() + 1);
        output.push(ALGORITHM_NONE);
        output.extend_from_slice(payload);
        return Ok(output);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(payload)
        .map_err(|_| CompressionError::InvalidCompressedData)?;
    let compressed = encoder
        .finish()
        .map_err(|_| CompressionError::InvalidCompressedData)?;

    let mut output = Vec::with_capacity(compressed.len() + 1);
    output.push(ALGORITHM_ZLIB);
    output.extend_from_slice(&compressed);
    Ok(output)
}

/// Decode one Bedrock batch and enforce a decompressed-size limit.
pub fn decode_batch(input: &[u8]) -> Result<Vec<u8>, CompressionError> {
    let (&algorithm, payload) = input.split_first().ok_or(CompressionError::EmptyInput)?;

    match algorithm {
        ALGORITHM_NONE => {
            if payload.len() > MAX_BATCH_SIZE {
                return Err(CompressionError::PayloadTooLarge);
            }
            Ok(payload.to_vec())
        }
        ALGORITHM_ZLIB => {
            let decoder = ZlibDecoder::new(payload);
            let mut limited = decoder.take((MAX_BATCH_SIZE + 1) as u64);
            let mut output = Vec::new();
            limited
                .read_to_end(&mut output)
                .map_err(|_| CompressionError::InvalidCompressedData)?;
            if output.len() > MAX_BATCH_SIZE {
                return Err(CompressionError::PayloadTooLarge);
            }
            Ok(output)
        }
        other => Err(CompressionError::UnsupportedAlgorithm(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uncompressed_batch_round_trips_when_compression_is_disabled() {
        let payload = b"small packet batch";
        let encoded = encode_batch(payload, 0).unwrap();
        assert_eq!(encoded[0], ALGORITHM_NONE);
        assert_eq!(decode_batch(&encoded).unwrap(), payload);
    }

    #[test]
    fn zlib_batch_round_trips() {
        let payload = vec![42; 4096];
        let encoded = encode_batch(&payload, 1).unwrap();
        assert_eq!(encoded[0], ALGORITHM_ZLIB);
        assert_eq!(decode_batch(&encoded).unwrap(), payload);
    }

    #[test]
    fn threshold_keeps_smaller_batches_uncompressed() {
        let encoded = encode_batch(b"tiny", 128).unwrap();
        assert_eq!(encoded, [ALGORITHM_NONE, b't', b'i', b'n', b'y']);
    }

    #[test]
    fn decoder_rejects_empty_and_unknown_headers() {
        assert_eq!(decode_batch(&[]), Err(CompressionError::EmptyInput));
        assert_eq!(
            decode_batch(&[77, 1, 2]),
            Err(CompressionError::UnsupportedAlgorithm(77))
        );
    }

    #[test]
    fn decoder_rejects_invalid_zlib_stream() {
        assert_eq!(
            decode_batch(&[ALGORITHM_ZLIB, 1, 2, 3]),
            Err(CompressionError::InvalidCompressedData)
        );
    }
}
