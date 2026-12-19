//! Bounded decoding of the first Bedrock Login packet.
//!
//! This module only decodes the packet envelope. The connection-request token envelope
//! and its JWT chain must be authenticated before any identity fields are
//! trusted or a player session is created.

use crate::codec::{decode_var_u32, Packet};

pub const LOGIN_PACKET_ID: u32 = 1;
pub const MAX_CONNECTION_REQUEST_BYTES: usize = 128 * 1024;

pub const MAX_CHAIN_JSON_BYTES: usize = 64 * 1024;
pub const MAX_JWT_BYTES: usize = 32 * 1024;
pub const MAX_CHAIN_TOKENS: usize = 8;
pub const MAX_CLIENT_DATA_TOKEN_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginConnectionRequest {
    pub certificate_chain: Vec<String>,
    pub authentication_type: u8,
    pub multiplayer_token: String,
    pub client_data_token: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginRequestError {
    TruncatedChainLength,
    InvalidChainLength,
    ChainJsonTooLarge,
    TruncatedChainJson,
    InvalidChainJson,
    InvalidCertificate,
    TooManyChainTokens,
    InvalidChainToken,
    InvalidAuthenticationType,
    InvalidMultiplayerToken,
    TruncatedClientDataLength,
    InvalidClientDataLength,
    ClientDataTokenTooLarge,
    TruncatedClientDataToken,
    InvalidClientDataToken,
    TrailingBytes,
}

impl std::fmt::Display for LoginRequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for LoginRequestError {}

/// Structural parsing only. JWT signatures and claims must be authenticated
/// before any identity or client-data fields are trusted.
pub fn parse_connection_request(input: &[u8]) -> Result<LoginConnectionRequest, LoginRequestError> {
    let mut cursor = 0usize;
    let chain_json_len =
        read_i32_length(input, &mut cursor, LoginRequestError::TruncatedChainLength)?;
    if chain_json_len == 0 {
        return Err(LoginRequestError::InvalidChainLength);
    }
    if chain_json_len > MAX_CHAIN_JSON_BYTES {
        return Err(LoginRequestError::ChainJsonTooLarge);
    }
    let chain_json = take_bytes(input, &mut cursor, chain_json_len)
        .ok_or(LoginRequestError::TruncatedChainJson)?;
    let value: serde_json::Value =
        serde_json::from_slice(chain_json).map_err(|_| LoginRequestError::InvalidChainJson)?;

    let certificate_value = value.get("Certificate").unwrap_or(&value);
    let certificate: serde_json::Value = match certificate_value {
        serde_json::Value::String(encoded) => {
            serde_json::from_str(encoded).map_err(|_| LoginRequestError::InvalidCertificate)?
        }
        other => other.clone(),
    };
    let chain_value = certificate
        .get("chain")
        .and_then(serde_json::Value::as_array)
        .or_else(|| value.get("chain").and_then(serde_json::Value::as_array))
        .ok_or(LoginRequestError::InvalidCertificate)?;
    if chain_value.is_empty() || chain_value.len() > MAX_CHAIN_TOKENS {
        return Err(LoginRequestError::TooManyChainTokens);
    }
    let mut certificate_chain = Vec::with_capacity(chain_value.len());
    for token in chain_value {
        let token = token.as_str().ok_or(LoginRequestError::InvalidChainToken)?;
        if token.len() > MAX_JWT_BYTES || token.bytes().any(|b| b.is_ascii_whitespace()) {
            return Err(LoginRequestError::InvalidChainToken);
        }
        certificate_chain.push(token.to_owned());
    }

    let authentication_type = match value.get("AuthenticationType") {
        None => 0,
        Some(value) => value
            .as_u64()
            .filter(|number| *number <= u8::MAX as u64)
            .ok_or(LoginRequestError::InvalidAuthenticationType)? as u8,
    };
    let multiplayer_token = match value.get("Token") {
        None => "",
        Some(serde_json::Value::String(token)) => token.as_str(),
        Some(_) => return Err(LoginRequestError::InvalidMultiplayerToken),
    };
    if multiplayer_token.len() > MAX_JWT_BYTES
        || (!multiplayer_token.is_empty()
            && multiplayer_token.bytes().any(|b| b.is_ascii_whitespace()))
    {
        return Err(LoginRequestError::InvalidMultiplayerToken);
    }

    let client_data_len = read_i32_length(
        input,
        &mut cursor,
        LoginRequestError::TruncatedClientDataLength,
    )?;
    if client_data_len == 0 {
        return Err(LoginRequestError::InvalidClientDataLength);
    }
    if client_data_len > MAX_CLIENT_DATA_TOKEN_BYTES {
        return Err(LoginRequestError::ClientDataTokenTooLarge);
    }
    let client_data = take_bytes(input, &mut cursor, client_data_len)
        .ok_or(LoginRequestError::TruncatedClientDataToken)?;
    if cursor != input.len() {
        return Err(LoginRequestError::TrailingBytes);
    }
    let client_data_token =
        std::str::from_utf8(client_data).map_err(|_| LoginRequestError::InvalidClientDataToken)?;
    if client_data_token.split('.').count() != 3
        || client_data_token.bytes().any(|b| b.is_ascii_whitespace())
    {
        return Err(LoginRequestError::InvalidClientDataToken);
    }

    Ok(LoginConnectionRequest {
        certificate_chain,
        authentication_type,
        multiplayer_token: multiplayer_token.to_owned(),
        client_data_token: client_data_token.to_owned(),
    })
}

fn read_i32_length(
    input: &[u8],
    cursor: &mut usize,
    truncated: LoginRequestError,
) -> Result<usize, LoginRequestError> {
    let end = cursor.checked_add(4).ok_or_else(|| truncated.clone())?;
    let bytes: [u8; 4] = input
        .get(*cursor..end)
        .ok_or_else(|| truncated.clone())?
        .try_into()
        .map_err(|_| truncated)?;
    *cursor = end;
    let length = i32::from_le_bytes(bytes);
    usize::try_from(length).map_err(|_| LoginRequestError::InvalidChainLength)
}

fn take_bytes<'a>(input: &'a [u8], cursor: &mut usize, length: usize) -> Option<&'a [u8]> {
    let end = cursor.checked_add(length)?;
    let bytes = input.get(*cursor..end)?;
    *cursor = end;
    Some(bytes)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginPacket {
    pub client_protocol_version: i32,
    /// Opaque encoded connection-request token data. Never trust its claims
    /// before validating the certificate chain and client-data signature.
    pub connection_request: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginDecodeError {
    WrongPacketId,
    TruncatedProtocolVersion,
    TruncatedLength,
    LengthTooLarge,
    TruncatedConnectionRequest,
    TrailingBytes,
}

impl std::fmt::Display for LoginDecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongPacketId => write!(f, "expected Bedrock Login packet (ID 1)"),
            Self::TruncatedProtocolVersion => {
                write!(f, "Login packet has no complete protocol version")
            }
            Self::TruncatedLength => write!(f, "Login connection-request length is truncated"),
            Self::LengthTooLarge => write!(f, "Login connection request exceeds 128 KiB"),
            Self::TruncatedConnectionRequest => write!(f, "Login connection request is truncated"),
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

    let connection_request = packet.payload[request_start..request_end].to_vec();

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
        let decoded = decode_login_packet(&packet(2225, &[0xff, 0x00, 0x7f])).unwrap();
        assert_eq!(decoded.client_protocol_version, 2225);
        assert_eq!(decoded.connection_request, vec![0xff, 0x00, 0x7f]);
    }

    fn append_i32_le(buffer: &mut Vec<u8>, value: usize) {
        buffer.extend_from_slice(&(value as i32).to_le_bytes());
    }

    fn connection_request(json: &[u8], client_data: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        append_i32_le(&mut bytes, json.len());
        bytes.extend_from_slice(json);
        append_i32_le(&mut bytes, client_data.len());
        bytes.extend_from_slice(client_data);
        bytes
    }

    #[test]
    fn parses_modern_login_connection_request_envelope() {
        let certificate = r#"{"chain":["first.jwt","second.jwt"]}"#;
        let json = serde_json::json!({
            "Certificate": certificate,
            "AuthenticationType": 2,
            "Token": "multiplayer.jwt"
        })
        .to_string();
        let parsed = parse_connection_request(&connection_request(
            json.as_bytes(),
            b"header.payload.signature",
        ))
        .unwrap();
        assert_eq!(parsed.certificate_chain, ["first.jwt", "second.jwt"]);
        assert_eq!(parsed.authentication_type, 2);
        assert_eq!(parsed.multiplayer_token, "multiplayer.jwt");
        assert_eq!(parsed.client_data_token, "header.payload.signature");
    }

    #[test]
    fn parses_legacy_certificate_object() {
        let json = br#"{"Certificate":{"chain":["legacy.jwt"]},"Token":""}"#;
        let parsed =
            parse_connection_request(&connection_request(json, b"header.payload.signature"))
                .unwrap();
        assert_eq!(parsed.certificate_chain, ["legacy.jwt"]);
        assert_eq!(parsed.authentication_type, 0);
    }

    #[test]
    fn rejects_non_string_multiplayer_token() {
        let json = br#"{"Certificate":{"chain":["legacy.jwt"]},"Token":7}"#;
        assert_eq!(
            parse_connection_request(&connection_request(
                json,
                b"header.payload.signature"
            )),
            Err(LoginRequestError::InvalidMultiplayerToken)
        );
    }

    #[test]
    fn rejects_truncated_and_oversized_login_request_parts() {
        assert_eq!(
            parse_connection_request(&[1, 0, 0]),
            Err(LoginRequestError::TruncatedChainLength)
        );
        let mut too_large = Vec::new();
        append_i32_le(&mut too_large, MAX_CHAIN_JSON_BYTES + 1);
        assert_eq!(
            parse_connection_request(&too_large),
            Err(LoginRequestError::ChainJsonTooLarge)
        );
        assert_eq!(
            parse_connection_request(&connection_request(
                br#"{"Certificate":{"chain":["a"]}}"#,
                b"bad"
            )),
            Err(LoginRequestError::InvalidClientDataToken)
        );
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
        let mut trailing = packet(2225, b"{}");
        trailing.payload.push(0);
        assert_eq!(
            decode_login_packet(&trailing),
            Err(LoginDecodeError::TrailingBytes)
        );
    }
}
