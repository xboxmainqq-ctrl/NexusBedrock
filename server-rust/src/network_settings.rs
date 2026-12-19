//! NetworkSettingsPacket (packet ID 143) for Bedrock 1.26.60.

use crate::codec::Packet;
use crate::compression::{self, BatchCompressionAlgorithm, CompressionError};

pub const NETWORK_SETTINGS_PACKET_ID: u32 = 143;

pub const REQUEST_NETWORK_SETTINGS_PACKET_ID: u32 = 193;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkSettingsRequest {
    pub client_protocol_version: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkSettingsRequestError {
    WrongPacketId,
    InvalidPayloadLength,
}

impl std::fmt::Display for NetworkSettingsRequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongPacketId => write!(f, "expected RequestNetworkSettings packet (ID 193)"),
            Self::InvalidPayloadLength => {
                write!(f, "RequestNetworkSettings payload must be exactly 4 bytes")
            }
        }
    }
}

impl std::error::Error for NetworkSettingsRequestError {}

impl NetworkSettingsRequest {
    /// Decode the initial client packet. The protocol version is a big-endian
    /// signed 32-bit integer and no additional fields are permitted.
    pub fn decode(packet: &Packet) -> Result<Self, NetworkSettingsRequestError> {
        if packet.id != REQUEST_NETWORK_SETTINGS_PACKET_ID {
            return Err(NetworkSettingsRequestError::WrongPacketId);
        }
        let version: [u8; 4] = packet
            .payload
            .as_slice()
            .try_into()
            .map_err(|_| NetworkSettingsRequestError::InvalidPayloadLength)?;
        Ok(Self {
            client_protocol_version: i32::from_be_bytes(version),
        })
    }

    pub fn is_compatible_with(self, expected_protocol: i32) -> bool {
        self.client_protocol_version == expected_protocol
    }
}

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

        compression::encode_batch_with_algorithm(payload, self.compression_threshold, algorithm)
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
    fn decodes_initial_request_network_settings_packet() {
        let request = NetworkSettingsRequest::decode(&Packet {
            id: REQUEST_NETWORK_SETTINGS_PACKET_ID,
            payload: 2225i32.to_be_bytes().to_vec(),
        })
        .unwrap();
        assert_eq!(request.client_protocol_version, 2225);
        assert!(request.is_compatible_with(2225));
        assert!(!request.is_compatible_with(2259));
    }

    #[test]
    fn rejects_request_network_settings_with_wrong_size_or_id() {
        assert_eq!(
            NetworkSettingsRequest::decode(&Packet {
                id: REQUEST_NETWORK_SETTINGS_PACKET_ID,
                payload: vec![0, 0, 8],
            }),
            Err(NetworkSettingsRequestError::InvalidPayloadLength)
        );
        assert_eq!(
            NetworkSettingsRequest::decode(&Packet {
                id: NETWORK_SETTINGS_PACKET_ID,
                payload: vec![0; 4],
            }),
            Err(NetworkSettingsRequestError::WrongPacketId)
        );
    }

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
        assert_eq!(
            batch,
            [compression::ALGORITHM_NONE, b'p', b'l', b'a', b'i', b'n']
        );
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
