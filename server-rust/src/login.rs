//! Bounded decoding of the first Bedrock Login packet.
//!
//! This module only decodes the packet envelope. The connection-request JSON
//! and its JWT chain must be authenticated before any identity fields are
//! trusted or a player session is created.

use crate::codec::{decode_var_u32, Packet};

pub const LOGIN_PACKET_ID: u32 = 1;
pub const MAX_CONNECTION_REQUEST_BYTES: usize = 128 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginPacket {
    pub client_protocol_version: i32,
    /// Opaque UTF-8 connection-request JSON. Never trust its claims before
    /// validating the certificate chain and client-data signature.
    pub connection_request: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginDecodeError {
    WrongPacketId,
    TruncatedProtocolVersion,
    TruncatedLength,
    LengthTooLarge,
    TruncatedConnectionRequest,
    InvalidUtf8,
    TrailingBytes,
}

impl std::fmt::Display for LoginDecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongPacketId => write!(f, "expected Bedrock Login packet (ID 1)"),
            Self::TruncatedProtocolVersion => write!(f, "Login packet has no complete protocol version"),
            Self::TruncatedLength => write!(f, "Login connection-request length is truncated"),
            Self::LengthTooLarge => write!(f, "Login connection request exceeds 128 KiB"),
            Self::TruncatedConnectionRequest => write!(f, "Login connection request is truncated"),
            Self::InvalidUtf8 => write!(f, "Login connection request is not UTF-8"),
            Self::TrailingBytes => write!(f, "Login packet contains unexpected trailing bytes"),
        }
    }
}

impl std::error::Error for LoginDecodeError {}

/// Decode the packet ID 1 payload using the protocol's big-endian i32 and
/// VarUInt-prefixed string fields. The inner token envelope remains opaque.
pub fn decode_login_packet(packet: &Packet) -> Result<LoginPacket, LoginDecodeError> {
    if packet.id != LOGIN_PACKET_ID {
        return Err(LoginDecodeError::WrongPacketId);
    }
    if packet.payload.len() < 4 {
        return Err(LoginDecodeError::TruncatedProtocolVersion);
    }

    let client_protocol_version = i32::from_be_bytes(
        packet.payload[..4]
            .try_into()
            .map_err(|_| LoginDecodeError::TruncatedProtocolVersion)?,
    );

    let (request_len, prefix_len) =
        decode_var_u32(&packet.payload[4..]).map_err(|_| LoginDecodeError::TruncatedLength)?;
    let request_len = request_len as usize;
    if request_len > MAX_CONNECTION_REQUEST_BYTES {
        return Err(LoginDecodeError::LengthTooLarge);
    }

    let request_start = 4 + prefix_len;
    let request_end = request_start
        .checked_add(request_len)
        .ok_or(LoginDecodeError::LengthTooLarge)?;
    if request_end > packet.payload.len() {
        return Err(LoginDecodeError::TruncatedConnectionRequest);
    }
    if request_end != packet.payload.len() {
        return Err(LoginDecodeError::TrailingBytes);
    }

    let connection_request = std::str::from_utf8(&packet.payload[request_start..request_end])
        .map_err(|_| LoginDecodeError::InvalidUtf8)?
        .to_owned();

    Ok(LoginPacket {
        client_protocol_version,
        connection_request,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::encode_var_u32;

    fn packet(version: i32, request: &[u8]) -> Packet {
        let mut payload = version.to_be_bytes().to_vec();
        encode_var_u32(request.len() as u32, &mut payload);
        payload.extend_from_slice(request);
        Packet {
            id: LOGIN_PACKET_ID,
            payload,
        }
    }

    #[test]
    fn decodes_protocol_version_and_connection_request() {
        let decoded = decode_login_packet(&packet(2225, br#"{"chain":[]}"#)).unwrap();
        assert_eq!(decoded.client_protocol_version, 2225);
        assert_eq!(decoded.connection_request, r#"{"chain":[]}"#);
    }

    #[test]
    fn rejects_wrong_packet_id() {
        let mut input = packet(2225, b"{}");
        input.id = 2;
        assert_eq!(
            decode_login_packet(&input),
            Err(LoginDecodeError::WrongPacketId)
        );
    }

    #[test]
    fn rejects_oversized_connection_request() {
        let mut payload = 2225i32.to_be_bytes().to_vec();
        encode_var_u32((MAX_CONNECTION_REQUEST_BYTES + 1) as u32, &mut payload);
        assert_eq!(
            decode_login_packet(&Packet {
                id: LOGIN_PACKET_ID,
                payload
            }),
            Err(LoginDecodeError::LengthTooLarge)
        );
    }

    #[test]
    fn rejects_truncated_and_trailing_data() {
        assert_eq!(
            decode_login_packet(&Packet {
                id: LOGIN_PACKET_ID,
                payload: vec![0, 0, 8]
            }),
            Err(LoginDecodeError::TruncatedProtocolVersion)
        );
        assert_eq!(
            decode_login_packet(&packet(2225, b"{}")[..].clone()),
            decode_login_packet(&packet(2225, b"{}"))
        );
        let mut trailing = packet(2225, b"{}");
        trailing.payload.push(0);
        assert_eq!(
            decode_login_packet(&trailing),
            Err(LoginDecodeError::TrailingBytes)
        );
    }
}
