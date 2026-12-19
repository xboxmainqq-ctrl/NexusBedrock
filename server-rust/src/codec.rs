//! Small, dependency-free primitives for Bedrock packet framing.
//!
//! Bedrock packet IDs and lengths use unsigned variable-length integers.
//! This module deliberately does not implement compression, encryption,
//! login, or the NetherNet/WebRTC transport.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    TruncatedVarInt,
    VarIntTooLong,
    PayloadTooLarge,
    TruncatedPacket,
    PacketTooLarge,
    BatchTooLarge,
    TooManyPackets,
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TruncatedVarInt => write!(f, "truncated variable-length integer"),
            Self::VarIntTooLong => write!(f, "variable-length integer exceeds 5 bytes"),
            Self::PayloadTooLarge => write!(f, "packet payload is too large"),
            Self::TruncatedPacket => write!(f, "packet batch ends in the middle of a packet"),
            Self::PacketTooLarge => write!(f, "packet exceeds the configured size limit"),
            Self::BatchTooLarge => write!(f, "packet batch exceeds the 8 MiB limit"),
            Self::TooManyPackets => write!(f, "packet batch contains too many packets"),
        }
    }
}

impl std::error::Error for CodecError {}

/// Encode an unsigned 32-bit integer using the Bedrock VarInt representation.
pub fn encode_var_u32(mut value: u32, output: &mut Vec<u8>) {
    while value >= 0x80 {
        output.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}

/// Decode an unsigned 32-bit VarInt and return (value, bytes_consumed).
pub fn decode_var_u32(input: &[u8]) -> Result<(u32, usize), CodecError> {
    let mut value = 0u32;

    for index in 0..5 {
        let byte = *input.get(index).ok_or(CodecError::TruncatedVarInt)?;
        if index == 4 && (byte & 0xf0) != 0 {
            return Err(CodecError::VarIntTooLong);
        }

        value |= u32::from(byte & 0x7f) << (index * 7);
        if byte & 0x80 == 0 {
            return Ok((value, index + 1));
        }
    }

    Err(CodecError::VarIntTooLong)
}

/// A decoded Bedrock packet: a VarInt packet ID followed by its payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub id: u32,
    pub payload: Vec<u8>,
}

impl Packet {
    pub fn encode(&self) -> Result<Vec<u8>, CodecError> {
        if self.payload.len() > u32::MAX as usize {
            return Err(CodecError::PayloadTooLarge);
        }

        let mut output = Vec::with_capacity(5 + self.payload.len());
        encode_var_u32(self.id, &mut output);
        output.extend_from_slice(&self.payload);
        Ok(output)
    }

    pub fn decode(input: &[u8]) -> Result<Self, CodecError> {
        let (id, consumed) = decode_var_u32(input)?;
        Ok(Self {
            id,
            payload: input[consumed..].to_vec(),
        })
    }
}

/// Maximum decoded packet size accepted by the batch framing helpers (2 MiB).
pub const MAX_PACKET_SIZE: usize = 2 * 1024 * 1024;
/// Maximum encoded packet-batch size (matches the transport decompression cap).
pub const MAX_PACKET_BATCH_SIZE: usize = 8 * 1024 * 1024;
/// Defensive cap on packet count to avoid pathological tiny-packet allocations.
pub const MAX_PACKETS_PER_BATCH: usize = 65_536;

/// Encode packets into the length-prefixed payload used inside a Bedrock batch.
///
/// Compression and the outer batch header are deliberately handled by a
/// separate layer. Each packet is encoded as: VarUInt byte length + packet.
pub fn encode_packet_batch(packets: &[Packet]) -> Result<Vec<u8>, CodecError> {
    if packets.len() > MAX_PACKETS_PER_BATCH {
        return Err(CodecError::TooManyPackets);
    }

    let mut output = Vec::new();

    for packet in packets {
        let encoded = packet.encode()?;
        if encoded.len() > MAX_PACKET_SIZE {
            return Err(CodecError::PacketTooLarge);
        }
        let mut length_prefix = Vec::with_capacity(5);
        encode_var_u32(encoded.len() as u32, &mut length_prefix);
        let new_len = output
            .len()
            .checked_add(length_prefix.len())
            .and_then(|len| len.checked_add(encoded.len()))
            .ok_or(CodecError::BatchTooLarge)?;
        if new_len > MAX_PACKET_BATCH_SIZE {
            return Err(CodecError::BatchTooLarge);
        }
        output.extend_from_slice(&length_prefix);
        output.extend_from_slice(&encoded);
    }

    Ok(output)
}

/// Decode a decompressed batch payload into individual Bedrock packets.
pub fn decode_packet_batch(input: &[u8]) -> Result<Vec<Packet>, CodecError> {
    if input.len() > MAX_PACKET_BATCH_SIZE {
        return Err(CodecError::BatchTooLarge);
    }

    let mut packets = Vec::new();
    let mut offset = 0;

    while offset < input.len() {
        if packets.len() >= MAX_PACKETS_PER_BATCH {
            return Err(CodecError::TooManyPackets);
        }
        let (packet_len, prefix_len) = decode_var_u32(&input[offset..])?;
        offset += prefix_len;

        let packet_len = packet_len as usize;
        if packet_len > MAX_PACKET_SIZE {
            return Err(CodecError::PacketTooLarge);
        }

        let end = offset
            .checked_add(packet_len)
            .ok_or(CodecError::PacketTooLarge)?;
        if end > input.len() {
            return Err(CodecError::TruncatedPacket);
        }

        packets.push(Packet::decode(&input[offset..end])?);
        offset = end;
    }

    Ok(packets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_round_trips_boundaries() {
        for value in [0, 1, 127, 128, 255, 16_384, u32::MAX] {
            let mut encoded = Vec::new();
            encode_var_u32(value, &mut encoded);
            assert_eq!(decode_var_u32(&encoded), Ok((value, encoded.len())));
        }
    }

    #[test]
    fn packet_batch_round_trip_handles_multiple_packets() {
        let packets = vec![
            Packet {
                id: 1,
                payload: vec![10, 20],
            },
            Packet {
                id: 300,
                payload: vec![],
            },
            Packet {
                id: 0x1234,
                payload: vec![30, 40, 50],
            },
        ];
        let encoded = encode_packet_batch(&packets).unwrap();
        assert_eq!(decode_packet_batch(&encoded).unwrap(), packets);
    }

    #[test]
    fn packet_batch_rejects_truncated_packet_data() {
        // Declares a three-byte packet but provides only one byte.
        assert_eq!(
            decode_packet_batch(&[3, 1]),
            Err(CodecError::TruncatedPacket)
        );
    }

    #[test]
    fn packet_batch_rejects_packet_without_id() {
        // One-byte packet length followed by an empty packet body.
        assert_eq!(decode_packet_batch(&[0]), Err(CodecError::TruncatedVarInt));
    }

    #[test]
    fn packet_batch_encoder_rejects_too_many_packets() {
        let packets = vec![
            Packet {
                id: 0,
                payload: Vec::new(),
            };
            MAX_PACKETS_PER_BATCH + 1
        ];
        assert_eq!(
            encode_packet_batch(&packets),
            Err(CodecError::TooManyPackets)
        );
    }

    #[test]
    fn packet_batch_rejects_input_over_batch_limit() {
        assert_eq!(
            decode_packet_batch(&vec![0; MAX_PACKET_BATCH_SIZE + 1]),
            Err(CodecError::BatchTooLarge)
        );
    }

    #[test]
    fn packet_batch_rejects_too_many_tiny_packets() {
        // Each packet has a one-byte length prefix and a one-byte packet ID.
        let mut input = Vec::with_capacity(MAX_PACKETS_PER_BATCH * 2 + 2);
        for _ in 0..=MAX_PACKETS_PER_BATCH {
            input.extend_from_slice(&[1, 0]);
        }
        assert_eq!(decode_packet_batch(&input), Err(CodecError::TooManyPackets));
    }

    #[test]
    fn rejects_truncated_varint() {
        assert_eq!(decode_var_u32(&[0x80]), Err(CodecError::TruncatedVarInt));
    }

    #[test]
    fn packet_round_trip_preserves_payload() {
        let packet = Packet {
            id: 0x1234,
            payload: vec![0x10, 0x20, 0x30],
        };
        assert_eq!(Packet::decode(&packet.encode().unwrap()).unwrap(), packet);
    }
}
