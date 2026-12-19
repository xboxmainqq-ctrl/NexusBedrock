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
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TruncatedVarInt => write!(f, "truncated variable-length integer"),
            Self::VarIntTooLong => write!(f, "variable-length integer exceeds 5 bytes"),
            Self::PayloadTooLarge => write!(f, "packet payload is too large"),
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
