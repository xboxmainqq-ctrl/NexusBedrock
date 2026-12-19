//! Bedrock network-batch compression for the 1.26.60 protocol target.
//!
//! The batch prefix is one byte: 0 = zlib, 1 = raw Snappy, 255 = no
//! compression. NetworkSettingsPacket uses a separate uint16 enum; see
//! network_settings.rs.

use std::io::{Read, Write};

use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};

pub const ALGORITHM_ZLIB: u8 = 0;
pub const ALGORITHM_SNAPPY: u8 = 1;
pub const ALGORITHM_NONE: u8 = 0xff;
pub const MAX_BATCH_SIZE: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchCompressionAlgorithm {
    Zlib,
    Snappy,
    None,
}

impl BatchCompressionAlgorithm {
    pub const fn batch_header(self) -> u8 {
        match self {
            Self::Zlib => ALGORITHM_ZLIB,
            Self::Snappy => ALGORITHM_SNAPPY,
            Self::None => ALGORITHM_NONE,
        }
    }
}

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
            },
            Self::InvalidCompressedData => write!(f, "invalid compressed Bedrock batch"),
        }
    }
}

impl std::error::Error for CompressionError {}

/// Encode a batch using zlib when it meets a non-zero compression threshold.
pub fn encode_batch(
    payload: &[u8],
    compression_threshold: u16,
) -> Result<Vec<u8>, CompressionError> {
    encode_batch_with_algorithm(
        payload,
        compression_threshold,
        BatchCompressionAlgorithm::Zlib,
    )
}

/// Encode a batch with the selected algorithm. A zero threshold disables compression.
pub fn encode_batch_with_algorithm(
    payload: &[u8],
    compression_threshold: u16,
    algorithm: BatchCompressionAlgorithm,
) -> Result<Vec<u8>, CompressionError> {
    if payload.len() > MAX_BATCH_SIZE {
        return Err(CompressionError::PayloadTooLarge);
    }

    if algorithm == BatchCompressionAlgorithm::None
        || compression_threshold == 0
        || payload.len() < usize::from(compression_threshold)
    {
        let mut output = Vec::with_capacity(payload.len() + 1);
        output.push(ALGORITHM_NONE);
        output.extend_from_slice(payload);
        return Ok(output);
    }

    let compressed = match algorithm {
        BatchCompressionAlgorithm::Zlib => {
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
            encoder
                .write_all(payload)
                .map_err(|_| CompressionError::InvalidCompressedData)?;
            encoder
                .finish()
                .map_err(|_| CompressionError::InvalidCompressedData)?
        }
        BatchCompressionAlgorithm::Snappy => snap::raw::Encoder::new()
            .compress_vec(payload)
            .map_err(|_| CompressionError::InvalidCompressedData)?,
        BatchCompressionAlgorithm::None => unreachable!(),
    };

    let mut output = Vec::with_capacity(compressed.len() + 1);
    output.push(algorithm.batch_header());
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
        ALGORITHM_SNAPPY => {
            // Snappy stores the decompressed size in its block header.
            // Check it before decompress_vec, which allocates that size.
            let advertised = snap::raw::decompress_len(payload)
                .map_err(|_| CompressionError::InvalidCompressedData)?;
            if advertised > MAX_BATCH_SIZE {
                return Err(CompressionError::PayloadTooLarge);
            }

            let output = snap::raw::Decoder::new()
                .decompress_vec(payload)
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
    fn snappy_batch_round_trips() {
        let payload = vec![7; 4096];
        let encoded =
            encode_batch_with_algorithm(&payload, 1, BatchCompressionAlgorithm::Snappy).unwrap();
        assert_eq!(encoded[0], ALGORITHM_SNAPPY);
        assert_eq!(decode_batch(&encoded).unwrap(), payload);
    }

    #[test]
    fn threshold_keeps_smaller_batches_uncompressed() {
        let encoded = encode_batch(b"tiny", 128).unwrap();
        assert_eq!(encoded, [ALGORITHM_NONE, b't', b'i', b'n', b'y']);
    }

    #[test]
    fn none_algorithm_never_compresses() {
        let encoded =
            encode_batch_with_algorithm(b"payload", 1, BatchCompressionAlgorithm::None).unwrap();
        assert_eq!(
            encoded,
            [ALGORITHM_NONE, b'p', b'a', b'y', b'l', b'o', b'a', b'd']
        );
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
    fn decoder_rejects_invalid_compressed_streams() {
        assert_eq!(
            decode_batch(&[ALGORITHM_ZLIB, 1, 2, 3]),
            Err(CompressionError::InvalidCompressedData)
        );
        assert_eq!(
            decode_batch(&[ALGORITHM_SNAPPY, 1, 2, 3]),
            Err(CompressionError::InvalidCompressedData)
        );
    }
}
