//! Verification of legacy Bedrock Login ES384 certificate chains.
//!
//! Modern multiplayer-token authentication is handled separately. This module
//! supports the legacy one- and three-token certificate-chain format and
//! verifies the client-data JWT with the final chain key.

use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use p384::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use p384::pkcs8::DecodePublicKey;
use serde_json::Value;

use crate::login::LoginConnectionRequest;

const MAX_TOKEN_BYTES: usize = 32 * 1024;
const MAX_SEGMENT_BYTES: usize = 24 * 1024;
const MOJANG_PUBLIC_KEY: &str = "MHYwEAYHKoZIzj0CAQYFK4EEACIDYgAECRXueJeTDqNRRgJi/vlRufByu/2G0i2Ebt6YMar5QX/R0DIIyrJMcUpruK4QveTfJSTp3Shlq4Gk34cD/4GUWwkv0DVuzeuB+tXija7HBxii03NHDbPAD0AKnLr2wdAp";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginAuthError {
    UnsupportedChainLength,
    InvalidToken,
    UnsupportedAlgorithm,
    InvalidPublicKey,
    InvalidSignature,
    InvalidClaims,
    Expired,
    NotYetValid,
    InvalidIssuer,
    InvalidClientData,
}

impl std::fmt::Display for LoginAuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for LoginAuthError {}

#[derive(Debug, Clone, PartialEq)]
pub struct VerifiedLegacyLogin {
    pub xbox_authenticated: bool,
    pub identity_claims: Value,
    pub client_data_claims: Value,
    pub client_public_key_der: Vec<u8>,
}

struct VerifiedToken {
    claims: Value,
    next_key: Option<Vec<u8>>,
}

fn decode_segment(segment: &str) -> Result<Vec<u8>, LoginAuthError> {
    if segment.is_empty() || segment.len() > MAX_SEGMENT_BYTES {
        return Err(LoginAuthError::InvalidToken);
    }
    URL_SAFE_NO_PAD
        .decode(segment)
        .or_else(|_| URL_SAFE.decode(segment))
        .map_err(|_| LoginAuthError::InvalidToken)
}

fn decode_public_key(encoded: &str) -> Result<Vec<u8>, LoginAuthError> {
    if encoded.is_empty() || encoded.len() > 4096 {
        return Err(LoginAuthError::InvalidPublicKey);
    }
    let der = STANDARD
        .decode(encoded)
        .map_err(|_| LoginAuthError::InvalidPublicKey)?;
    p384::PublicKey::from_public_key_der(&der).map_err(|_| LoginAuthError::InvalidPublicKey)?;
    Ok(der)
}

fn verify_es384_jwt(
    token: &str,
    key_der: &[u8],
    now_unix: u64,
    expected_issuer: Option<&str>,
) -> Result<VerifiedToken, LoginAuthError> {
    if token.len() > MAX_TOKEN_BYTES {
        return Err(LoginAuthError::InvalidToken);
    }
    let mut parts = token.split('.');
    let header_part = parts.next().ok_or(LoginAuthError::InvalidToken)?;
    let claims_part = parts.next().ok_or(LoginAuthError::InvalidToken)?;
    let signature_part = parts.next().ok_or(LoginAuthError::InvalidToken)?;
    if parts.next().is_some() {
        return Err(LoginAuthError::InvalidToken);
    }

    let header: Value = serde_json::from_slice(&decode_segment(header_part)?)
        .map_err(|_| LoginAuthError::InvalidToken)?;
    if header.get("alg").and_then(Value::as_str) != Some("ES384") {
        return Err(LoginAuthError::UnsupportedAlgorithm);
    }
    if header.get("crit").is_some() || header.get("b64").is_some() {
        return Err(LoginAuthError::InvalidToken);
    }

    let signature_bytes = decode_segment(signature_part)?;
    let signature =
        Signature::from_slice(&signature_bytes).map_err(|_| LoginAuthError::InvalidToken)?;
    let public_key = p384::PublicKey::from_public_key_der(key_der)
        .map_err(|_| LoginAuthError::InvalidPublicKey)?;
    let verifying_key = VerifyingKey::from(public_key);
    let signing_input = format!("{header_part}.{claims_part}");
    verifying_key
        .verify(signing_input.as_bytes(), &signature)
        .map_err(|_| LoginAuthError::InvalidSignature)?;

    let claims: Value = serde_json::from_slice(&decode_segment(claims_part)?)
        .map_err(|_| LoginAuthError::InvalidClaims)?;
    let exp = claims
        .get("exp")
        .and_then(Value::as_u64)
        .ok_or(LoginAuthError::InvalidClaims)?;
    if exp <= now_unix {
        return Err(LoginAuthError::Expired);
    }
    if claims
        .get("nbf")
        .and_then(Value::as_u64)
        .is_some_and(|nbf| nbf > now_unix)
    {
        return Err(LoginAuthError::NotYetValid);
    }
    if let Some(issuer) = expected_issuer {
        if claims.get("iss").and_then(Value::as_str) != Some(issuer) {
            return Err(LoginAuthError::InvalidIssuer);
        }
    }

    let next_key = claims
        .get("identityPublicKey")
        .and_then(Value::as_str)
        .map(decode_public_key)
        .transpose()?;
    Ok(VerifiedToken { claims, next_key })
}

fn x5u_key(token: &str) -> Result<Vec<u8>, LoginAuthError> {
    let header_part = token
        .split('.')
        .next()
        .ok_or(LoginAuthError::InvalidToken)?;
    let header: Value = serde_json::from_slice(&decode_segment(header_part)?)
        .map_err(|_| LoginAuthError::InvalidToken)?;
    let x5u = header
        .get("x5u")
        .and_then(Value::as_str)
        .ok_or(LoginAuthError::InvalidPublicKey)?;
    decode_public_key(x5u)
}

/// Verify a legacy Login certificate chain and its separately signed ClientData JWT.
/// The pinned Mojang key is used only to classify a three-token chain as Xbox-authenticated.
pub fn verify_legacy_login(
    request: &LoginConnectionRequest,
    now_unix: u64,
) -> Result<VerifiedLegacyLogin, LoginAuthError> {
    let chain = &request.certificate_chain;
    if chain.len() != 1 && chain.len() != 3 {
        return Err(LoginAuthError::UnsupportedChainLength);
    }
    let mut key = x5u_key(&chain[0])?;
    let first = verify_es384_jwt(&chain[0], &key, now_unix, None)?;
    let xbox_authenticated = chain.len() == 3
        && first
            .next_key
            .as_deref()
            .is_some_and(|next| STANDARD.encode(next) == MOJANG_PUBLIC_KEY);

    let identity_claims = if chain.len() == 1 {
        if first
            .next_key
            .as_deref()
            .is_some_and(|next| next != key.as_slice())
        {
            return Err(LoginAuthError::InvalidClaims);
        }
        first.claims
    } else {
        if let Some(next) = first.next_key {
            key = next;
        }
        let second = verify_es384_jwt(&chain[1], &key, now_unix, Some("Mojang"))?;
        if let Some(next) = second.next_key {
            key = next;
        }
        let third = verify_es384_jwt(&chain[2], &key, now_unix, Some("Mojang"))?;
        if let Some(next) = third.next_key {
            key = next;
        }
        let extra_data = third
            .claims
            .get("extraData")
            .cloned()
            .ok_or(LoginAuthError::InvalidClaims)?;
        if xbox_authenticated
            && extra_data
                .get("XUID")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .is_empty()
        {
            return Err(LoginAuthError::InvalidClaims);
        }
        third.claims
    };

    let client_data = verify_es384_jwt(&request.client_data_token, &key, now_unix, None)
        .map_err(|_| LoginAuthError::InvalidClientData)?;
    Ok(VerifiedLegacyLogin {
        xbox_authenticated,
        identity_claims,
        client_data_claims: client_data.claims,
        client_public_key_der: key,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use p384::ecdsa::{signature::Signer, Signature, SigningKey};
    use p384::pkcs8::EncodePublicKey;

    fn signed_token(key: &SigningKey, claims: Value, extra_header: Option<(&str, &str)>) -> String {
        let mut header = serde_json::Map::new();
        header.insert("alg".into(), Value::String("ES384".into()));
        if let Some((name, value)) = extra_header {
            header.insert(name.into(), Value::String(value.into()));
        }
        let header = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&header).unwrap());
        let claims = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap());
        let input = format!("{header}.{claims}");
        let signature: Signature = key.sign(input.as_bytes());
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()))
    }

    #[test]
    fn verifies_self_signed_legacy_chain_and_client_data() {
        let key = SigningKey::from_slice(&[9u8; 48]).unwrap();
        let der = key.verifying_key().to_public_key_der().unwrap();
        let encoded_key = STANDARD.encode(der.as_bytes());
        let now = 1_900_000_000u64;
        let chain = signed_token(
            &key,
            serde_json::json!({
                "exp": now + 600,
                "nbf": now - 60,
                "extraData": {"displayName":"TestPlayer","identity":"00000000-0000-0000-0000-000000000001"},
                "identityPublicKey": encoded_key
            }),
            Some(("x5u", &encoded_key)),
        );
        let client_data = signed_token(
            &key,
            serde_json::json!({"exp": now + 600, "nbf": now - 60, "ServerAddress":"localhost:19132"}),
            None,
        );
        let request = LoginConnectionRequest {
            certificate_chain: vec![chain],
            authentication_type: 2,
            multiplayer_token: String::new(),
            client_data_token: client_data,
        };
        let verified = verify_legacy_login(&request, now).unwrap();
        assert!(!verified.xbox_authenticated);
        assert_eq!(
            verified.client_data_claims["ServerAddress"],
            "localhost:19132"
        );
        assert_eq!(verified.client_public_key_der, der.as_bytes());
    }

    #[test]
    fn one_token_chain_cannot_claim_xbox_authentication() {
        let key = SigningKey::from_slice(&[11u8; 48]).unwrap();
        let der = key.verifying_key().to_public_key_der().unwrap();
        let encoded_key = STANDARD.encode(der.as_bytes());
        let now = 1_900_000_000u64;
        let chain = signed_token(
            &key,
            serde_json::json!({
                "exp": now + 600,
                "identityPublicKey": MOJANG_PUBLIC_KEY
            }),
            Some(("x5u", &encoded_key)),
        );
        let client_data = signed_token(
            &key,
            serde_json::json!({"exp": now + 600}),
            None,
        );
        let request = LoginConnectionRequest {
            certificate_chain: vec![chain],
            authentication_type: 2,
            multiplayer_token: String::new(),
            client_data_token: client_data,
        };
        assert_eq!(
            verify_legacy_login(&request, now),
            Err(LoginAuthError::InvalidClaims)
        );
    }

    #[test]
    fn rejects_tampered_client_data_signature() {
        let key = SigningKey::from_slice(&[9u8; 48]).unwrap();
        let der = key.verifying_key().to_public_key_der().unwrap();
        let encoded_key = STANDARD.encode(der.as_bytes());
        let now = 1_900_000_000u64;
        let chain = signed_token(
            &key,
            serde_json::json!({"exp": now + 60, "identityPublicKey": encoded_key}),
            Some(("x5u", &encoded_key)),
        );
        let request = LoginConnectionRequest {
            certificate_chain: vec![chain],
            authentication_type: 2,
            multiplayer_token: String::new(),
            client_data_token: "bad.signature.value".into(),
        };
        assert_eq!(
            verify_legacy_login(&request, now),
            Err(LoginAuthError::InvalidClientData)
        );
    }

    #[test]
    fn rejects_expired_legacy_chain() {
        let key = SigningKey::from_slice(&[9u8; 48]).unwrap();
        let der = key.verifying_key().to_public_key_der().unwrap();
        let encoded_key = STANDARD.encode(der.as_bytes());
        let now = 1_900_000_000u64;
        let chain = signed_token(
            &key,
            serde_json::json!({"exp": now - 1, "identityPublicKey": encoded_key}),
            Some(("x5u", &encoded_key)),
        );
        let request = LoginConnectionRequest {
            certificate_chain: vec![chain],
            authentication_type: 2,
            multiplayer_token: String::new(),
            client_data_token: String::new(),
        };
        assert_eq!(
            verify_legacy_login(&request, now),
            Err(LoginAuthError::Expired)
        );
    }
}
