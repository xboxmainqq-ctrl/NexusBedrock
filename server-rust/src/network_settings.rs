//! NetworkSettingsPacket (packet ID 143) for Bedrock 1.26.60.

use crate::codec::Packet;
use crate::compression::{self, BatchCompressionAlgorithm, CompressionError};

pub const NETWORK_SETTINGS_PACKET_ID: u32 = 143;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum NetworkCompressionAlgorithm {
    Zlib = 0,
    Snappy = 1,
    None = 65_535,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NetworkSettings {
    pub compression_threshold: u16,
    pub compression_algorithm: NetworkCompressionAlgorithm,
    pub client_throttle_enabled: bool,
    pub client_throttle_threshold: u8,
    pub client_throttle_scalar: f32,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            compression_threshold: 1,
            compression_algorithm: NetworkCompressionAlgorithm::Zlib,
            client_throttle_enabled: false,
            client_throttle_threshold: 0,
            client_throttle_scalar: 0.0,
        }
    }
}

impl NetworkSettings {
    /// Encode an outgoing batch using the compression negotiated in packet 143.
    ///
    /// The algorithm byte in the batch is selected from the same settings
    /// that are serialized to the client, preventing a local configuration
    /// mismatch between NetworkSettingsPacket and outgoing traffic.
    pub fn encode_batch(self, payload: &[u8]) -> Result<Vec<u8>, CompressionError> {
        let algorithm = match self.compression_algorithm {
            NetworkCompressionAlgorithm::Zlib => BatchCompressionAlgorithm::Zlib,
            NetworkCompressionAlgorithm::Snappy => BatchCompressionAlgorithm::Snappy,
            NetworkCompressionAlgorithm::None => BatchCompressionAlgorithm::None,
        };

        compression::encode_batch_with_algorithm(
            payload,
            self.compression_threshold,
            algorithm,
        )
    }

    /// Build packet 143. Numeric fields use Bedrock's little-endian wire order.
    pub fn to_packet(self) -> Packet {
        let mut payload = Vec::with_capacity(10);
        payload.extend_from_slice(&self.compression_threshold.to_le_bytes());
        payload.extend_from_slice(&(self.compression_algorithm as u16).to_le_bytes());
        payload.push(u8::from(self.client_throttle_enabled));
        payload.push(self.client_throttle_threshold);
        payload.extend_from_slice(&self.client_throttle_scalar.to_le_bytes());

        Packet {
            id: NETWORK_SETTINGS_PACKET_ID,
            payload,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_encode_expected_packet_fields() {
        let packet = NetworkSettings::default().to_packet();
        assert_eq!(packet.id, 143);
        assert_eq!(packet.payload, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn none_algorithm_uses_the_1_26_60_u16_value() {
        let packet = NetworkSettings {
            compression_threshold: 0,
            compression_algorithm: NetworkCompressionAlgorithm::None,
            client_throttle_enabled: false,
            client_throttle_threshold: 0,
            client_throttle_scalar: 0.0,
        }
        .to_packet();

        assert_eq!(&packet.payload[2..4], &[0xff, 0xff]);
    }

    #[test]
    fn outgoing_batches_follow_negotiated_zlib_algorithm() {
        let settings = NetworkSettings {
            compression_threshold: 1,
            ..NetworkSettings::default()
        };
        let batch = settings.encode_batch(&vec![42; 256]).unwrap();
        assert_eq!(batch[0], compression::ALGORITHM_ZLIB);
        assert_eq!(compression::decode_batch(&batch).unwrap(), vec![42; 256]);
    }

    #[test]
    fn outgoing_batches_follow_negotiated_snappy_algorithm() {
        let settings = NetworkSettings {
            compression_threshold: 1,
            compression_algorithm: NetworkCompressionAlgorithm::Snappy,
            ..NetworkSettings::default()
        };
        let batch = settings.encode_batch(&vec![7; 256]).unwrap();
        assert_eq!(batch[0], compression::ALGORITHM_SNAPPY);
        assert_eq!(compression::decode_batch(&batch).unwrap(), vec![7; 256]);
    }

    #[test]
    fn outgoing_batches_follow_negotiated_no_compression() {
        let settings = NetworkSettings {
            compression_threshold: 1,
            compression_algorithm: NetworkCompressionAlgorithm::None,
            ..NetworkSettings::default()
        };
        let batch = settings.encode_batch(b"plain").unwrap();
        assert_eq!(batch, [compression::ALGORITHM_NONE, b'p', b'l', b'a', b'i', b'n']);
    }

    #[test]
    fn throttle_fields_are_serialized() {
        let packet = NetworkSettings {
            compression_threshold: 512,
            compression_algorithm: NetworkCompressionAlgorithm::Snappy,
            client_throttle_enabled: true,
            client_throttle_threshold: 9,
            client_throttle_scalar: 0.5,
        }
        .to_packet();

        assert_eq!(&packet.payload[..4], &[0, 2, 1, 0]);
        assert_eq!(&packet.payload[4..6], &[1, 9]);
        assert_eq!(&packet.payload[6..10], &0.5f32.to_le_bytes());
    }
}
