//! Bounded SDP inspection helpers for the NetherNet signaling layer.
//!
//! This module does not authenticate identity assertions. It only extracts
//! the exact inputs that a later cryptographic verifier must validate.

use std::fmt;

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use base64::Engine;
use p384::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use p384::pkcs8::DecodePublicKey;
use serde::Deserialize;

pub const MAX_SDP_BYTES: usize = 256 * 1024;
const MAX_FINGERPRINTS: usize = 16;
const MAX_IDENTITY_BYTES: usize = 64 * 1024;
const MAX_DECODED_IDENTITY_BYTES: usize = 48 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fingerprint {
    pub algorithm: String,
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSdp {
    pub identity: Option<String>,
    pub fingerprints: Vec<Fingerprint>,
    pub without_identity: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdpError {
    TooLarge,
    InvalidUtf8,
    MissingVersion,
    DuplicateIdentity,
    EmptyIdentity,
    InvalidFingerprint,
    TooManyFingerprints,
    InvalidIdentityEncoding,
    InvalidIdentityJson,
    InvalidIdentityProtocol,
    InvalidAssertionJson,
    InvalidDetachedJws,
    UnsupportedJwsAlgorithm,
    InvalidPublicKey,
    InvalidSignature,
}

impl fmt::Display for SdpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for SdpError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientIdentity {
    pub auth_domain: String,
    pub token: String,
    pub fingerprints_jws: String,
}

#[derive(Deserialize)]
struct IdentityEnvelope {
    idp: IdentityProvider,
    assertion: String,
}
#[derive(Deserialize)]
struct IdentityProvider {
    domain: String,
    protocol: String,
}
#[derive(Deserialize)]
struct IdentityAssertion {
    token: String,
    fingerprints: String,
}

/// Decode and structurally validate the identity envelope. Cryptographic
/// JWT and detached-JWS verification must still happen separately.
pub fn parse_client_identity(encoded: &str) -> Result<ClientIdentity, SdpError> {
    if encoded.is_empty() || encoded.len() > MAX_IDENTITY_BYTES {
        return Err(SdpError::InvalidIdentityEncoding);
    }
    let decoded = STANDARD
        .decode(encoded)
        .or_else(|_| STANDARD_NO_PAD.decode(encoded))
        .map_err(|_| SdpError::InvalidIdentityEncoding)?;
    if decoded.len() > MAX_DECODED_IDENTITY_BYTES {
        return Err(SdpError::InvalidIdentityEncoding);
    }
    let envelope: IdentityEnvelope =
        serde_json::from_slice(&decoded).map_err(|_| SdpError::InvalidIdentityJson)?;
    if envelope.idp.protocol != "default"
        || envelope.idp.domain.is_empty()
        || envelope.idp.domain.len() > 255
        || envelope.idp.domain.bytes().any(|b| b.is_ascii_whitespace())
    {
        return Err(SdpError::InvalidIdentityProtocol);
    }
    let assertion: IdentityAssertion =
        serde_json::from_str(&envelope.assertion).map_err(|_| SdpError::InvalidAssertionJson)?;
    if assertion.token.is_empty()
        || assertion.token.len() > 32 * 1024
        || assertion.fingerprints.is_empty()
        || assertion.fingerprints.len() > 16 * 1024
    {
        return Err(SdpError::InvalidAssertionJson);
    }
    Ok(ClientIdentity {
        auth_domain: envelope.idp.domain,
        token: assertion.token,
        fingerprints_jws: assertion.fingerprints,
    })
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetachedJws {
    pub algorithm: String,
    pub signature: Vec<u8>,
}

/// Parse compact detached JWS syntax and its protected header. This is not
/// signature verification; that requires the authenticated cpk public key.
pub fn parse_detached_fingerprints_jws(value: &str) -> Result<DetachedJws, SdpError> {
    if value.len() > 16 * 1024 {
        return Err(SdpError::InvalidDetachedJws);
    }
    let mut parts = value.split('.');
    let header_part = parts.next().ok_or(SdpError::InvalidDetachedJws)?;
    let payload_part = parts.next().ok_or(SdpError::InvalidDetachedJws)?;
    let signature_part = parts.next().ok_or(SdpError::InvalidDetachedJws)?;
    if parts.next().is_some()
        || header_part.is_empty()
        || !payload_part.is_empty()
        || signature_part.is_empty()
    {
        return Err(SdpError::InvalidDetachedJws);
    }
    let header_bytes = URL_SAFE_NO_PAD
        .decode(header_part)
        .map_err(|_| SdpError::InvalidDetachedJws)?;
    if header_bytes.len() > 1024 {
        return Err(SdpError::InvalidDetachedJws);
    }
    let header: serde_json::Value =
        serde_json::from_slice(&header_bytes).map_err(|_| SdpError::InvalidDetachedJws)?;
    let algorithm = header
        .get("alg")
        .and_then(|v| v.as_str())
        .ok_or(SdpError::InvalidDetachedJws)?;
    if algorithm != "ES384" {
        return Err(SdpError::UnsupportedJwsAlgorithm);
    }
    if header.get("crit").is_some() || header.get("b64").is_some() {
        return Err(SdpError::InvalidDetachedJws);
    }
    let signature = URL_SAFE_NO_PAD
        .decode(signature_part)
        .map_err(|_| SdpError::InvalidDetachedJws)?;
    if signature.len() != 96 {
        return Err(SdpError::InvalidDetachedJws);
    }
    Ok(DetachedJws {
        algorithm: algorithm.to_owned(),
        signature,
    })
}

/// Verify the detached ES384 fingerprint assertion against a trusted P-384
/// SubjectPublicKeyInfo DER key. The caller must authenticate the JWT and its
/// cpk claim before passing the key to this function.
pub fn verify_detached_fingerprints_jws(
    value: &str,
    fingerprints: &[Fingerprint],
    cpk_der: &[u8],
) -> Result<(), SdpError> {
    let detached = parse_detached_fingerprints_jws(value)?;
    let public_key =
        p384::PublicKey::from_public_key_der(cpk_der).map_err(|_| SdpError::InvalidPublicKey)?;
    let verifying_key = VerifyingKey::from(&public_key);
    let signature =
        Signature::from_slice(&detached.signature).map_err(|_| SdpError::InvalidDetachedJws)?;
    let payload = canonical_fingerprint_payload(fingerprints)?;
    let encoded_payload = URL_SAFE_NO_PAD.encode(payload.as_bytes());
    let header_part = value
        .split('.')
        .next()
        .ok_or(SdpError::InvalidDetachedJws)?;
    let signing_input = format!("{header_part}.{encoded_payload}");
    verifying_key
        .verify(signing_input.as_bytes(), &signature)
        .map_err(|_| SdpError::InvalidSignature)
}

fn is_sha256_digest(value: &str) -> bool {
    let octets: Vec<&str> = value.split(':').collect();
    octets.len() == 32
        && octets.iter().all(|octet| {
            octet.len() == 2 && octet.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

/// Build the canonical JSON payload required by NetherNet's detached JWS.
pub fn canonical_fingerprint_payload(fingerprints: &[Fingerprint]) -> Result<String, SdpError> {
    if fingerprints.is_empty() || fingerprints.len() > MAX_FINGERPRINTS {
        return Err(SdpError::InvalidFingerprint);
    }

    let mut json = String::from("{\"fingerprint\":[");
    for (index, fingerprint) in fingerprints.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        let algorithm = fingerprint.algorithm.to_ascii_lowercase();
        let digest = fingerprint.digest.to_ascii_uppercase();
        if algorithm != "sha-256" || !is_sha256_digest(&digest) {
            return Err(SdpError::InvalidFingerprint);
        }
        json.push_str("{\"algorithm\":\"");
        json.push_str(&algorithm);
        json.push_str("\",\"digest\":\"");
        json.push_str(&digest);
        json.push_str("\"}");
    }
    json.push_str("]}");
    Ok(json)
}

/// Parse the identity and fingerprint attributes without trusting either one.
/// The identity line is removed from the SDP passed to the WebRTC library.
pub fn inspect_sdp(input: &[u8]) -> Result<ParsedSdp, SdpError> {
    if input.len() > MAX_SDP_BYTES {
        return Err(SdpError::TooLarge);
    }

    let text = std::str::from_utf8(input).map_err(|_| SdpError::InvalidUtf8)?;
    if !text
        .lines()
        .any(|line| line.trim_end_matches('\r') == "v=0")
    {
        return Err(SdpError::MissingVersion);
    }

    let mut identity = None;
    let mut fingerprints = Vec::new();
    let mut without_identity = String::with_capacity(text.len());

    for raw_line in text.split_inclusive('\n') {
        let line = raw_line.trim_end_matches('\n').trim_end_matches('\r');

        if let Some(value) = line.strip_prefix("a=identity:") {
            if identity.is_some() {
                return Err(SdpError::DuplicateIdentity);
            }
            if value.is_empty() || value.bytes().any(|byte| byte.is_ascii_whitespace()) {
                return Err(SdpError::EmptyIdentity);
            }
            identity = Some(value.to_owned());
            continue;
        }

        if let Some(value) = line.strip_prefix("a=fingerprint:") {
            if fingerprints.len() >= MAX_FINGERPRINTS {
                return Err(SdpError::TooManyFingerprints);
            }
            let mut fields = value.split_ascii_whitespace();
            let algorithm = fields.next().ok_or(SdpError::InvalidFingerprint)?;
            let digest = fields.next().ok_or(SdpError::InvalidFingerprint)?;
            if fields.next().is_some()
                || algorithm.is_empty()
                || digest.is_empty()
                || algorithm.to_ascii_lowercase() != "sha-256"
                || !is_sha256_digest(digest)
            {
                return Err(SdpError::InvalidFingerprint);
            }
            fingerprints.push(Fingerprint {
                algorithm: algorithm.to_ascii_lowercase(),
                digest: digest.to_ascii_uppercase(),
            });
        }

        without_identity.push_str(raw_line);
    }

    if fingerprints.is_empty() {
        return Err(SdpError::InvalidFingerprint);
    }

    Ok(ParsedSdp {
        identity,
        fingerprints,
        without_identity,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use p384::ecdsa::{signature::Signer, SigningKey};
    use p384::pkcs8::EncodePublicKey;

    const DIGEST: &str = "00:01:02:03:04:05:06:07:08:09:0A:0B:0C:0D:0E:0F:10:11:12:13:14:15:16:17:18:19:1A:1B:1C:1D:1E:1F";
    const OFFER: &str = concat!(
        "v=0\r\ns=-\r\na=fingerprint:sha-256 ",
        "00:01:02:03:04:05:06:07:08:09:0A:0B:0C:0D:0E:0F:10:11:12:13:14:15:16:17:18:19:1A:1B:1C:1D:1E:1F",
        "\r\na=identity:YWJj\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n"
    );

    #[test]
    fn extracts_identity_and_fingerprint_and_strips_identity() {
        let parsed = inspect_sdp(OFFER.as_bytes()).unwrap();
        assert_eq!(parsed.identity.as_deref(), Some("YWJj"));
        assert_eq!(parsed.fingerprints[0].algorithm, "sha-256");
        assert_eq!(parsed.fingerprints[0].digest, DIGEST);
        assert!(!parsed.without_identity.contains("a=identity:"));
        assert!(parsed.without_identity.contains("a=fingerprint:"));
    }

    #[test]
    fn parses_client_identity_envelope() {
        let assertion = r#"{"token":"jwt.value.signature","fingerprints":"aGVhZGVy..c2ln"}"#;
        let envelope = serde_json::json!({
            "idp": {"domain":"auth.minecraft.org","protocol":"default"},
            "assertion": assertion
        });
        let encoded = STANDARD.encode(envelope.to_string());
        let parsed = parse_client_identity(&encoded).unwrap();
        assert_eq!(parsed.auth_domain, "auth.minecraft.org");
        assert_eq!(parsed.token, "jwt.value.signature");
        assert_eq!(parsed.fingerprints_jws, "aGVhZGVy..c2ln");
    }

    #[test]
    fn rejects_invalid_identity_base64() {
        assert_eq!(
            parse_client_identity("%%%"),
            Err(SdpError::InvalidIdentityEncoding)
        );
    }

    #[test]
    fn rejects_wrong_identity_protocol() {
        let envelope = serde_json::json!({
            "idp": {"domain":"auth.minecraft.org","protocol":"other"},
            "assertion": "{}"
        });
        assert_eq!(
            parse_client_identity(&STANDARD.encode(envelope.to_string())),
            Err(SdpError::InvalidIdentityProtocol)
        );
    }

    #[test]
    fn parses_detached_es384_jws_header_and_signature() {
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"ES384"}"#);
        let signature = URL_SAFE_NO_PAD.encode(vec![7u8; 96]);
        let compact = format!("{header}..{signature}");
        let parsed = parse_detached_fingerprints_jws(&compact).unwrap();
        assert_eq!(parsed.algorithm, "ES384");
        assert_eq!(parsed.signature.len(), 96);
    }

    #[test]
    fn rejects_unsupported_b64_jws_header_parameter() {
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"ES384","b64":true}"#);
        let signature = URL_SAFE_NO_PAD.encode(vec![7u8; 96]);
        assert_eq!(
            parse_detached_fingerprints_jws(&format!("{header}..{signature}")),
            Err(SdpError::InvalidDetachedJws)
        );
    }

    #[test]
    fn verifies_detached_fingerprint_signature_with_trusted_p384_key() {
        let signing_key = SigningKey::from_slice(&[1u8; 48]).unwrap();
        let public_key_der = signing_key.verifying_key().to_public_key_der().unwrap();
        let fingerprints = vec![Fingerprint {
            algorithm: "sha-256".to_owned(),
            digest: DIGEST.to_owned(),
        }];
        let payload = canonical_fingerprint_payload(&fingerprints).unwrap();
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"ES384"}"#);
        let encoded_payload = URL_SAFE_NO_PAD.encode(payload.as_bytes());
        let signing_input = format!("{header}.{encoded_payload}");
        let signature: Signature = signing_key.sign(signing_input.as_bytes());
        let compact = format!(
            "{header}..{}",
            URL_SAFE_NO_PAD.encode(signature.to_bytes())
        );

        assert_eq!(
            verify_detached_fingerprints_jws(
                &compact,
                &fingerprints,
                public_key_der.as_bytes(),
            ),
            Ok(())
        );

        let changed = vec![Fingerprint {
            algorithm: "sha-256".to_owned(),
            digest: format!("FF:{}", &DIGEST[3..]),
        }];
        assert_eq!(
            verify_detached_fingerprints_jws(
                &compact,
                &changed,
                public_key_der.as_bytes(),
            ),
            Err(SdpError::InvalidSignature)
        );
    }

    #[test]
    fn rejects_non_detached_jws_payload() {
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"ES384"}"#);
        let signature = URL_SAFE_NO_PAD.encode(vec![7u8; 96]);
        assert_eq!(
            parse_detached_fingerprints_jws(&format!("{header}.payload.{signature}")),
            Err(SdpError::InvalidDetachedJws)
        );
    }

    #[test]
    fn rejects_unsupported_jws_algorithm() {
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256"}"#);
        let signature = URL_SAFE_NO_PAD.encode(vec![7u8; 96]);
        assert_eq!(
            parse_detached_fingerprints_jws(&format!("{header}..{signature}")),
            Err(SdpError::UnsupportedJwsAlgorithm)
        );
    }

    #[test]
    fn fingerprint_payload_uses_canonical_json() {
        let fingerprints = vec![Fingerprint {
            algorithm: "SHA-256".to_owned(),
            digest: DIGEST.to_ascii_lowercase(),
        }];
        assert_eq!(
            canonical_fingerprint_payload(&fingerprints).unwrap(),
            format!(
                r#"{{"fingerprint":[{{"algorithm":"sha-256","digest":"{}"}}]}}"#,
                DIGEST
            )
        );
    }

    #[test]
    fn rejects_short_sha256_digest() {
        let fingerprints = vec![Fingerprint {
            algorithm: "sha-256".into(),
            digest: "AA:BB:01".into(),
        }];
        assert_eq!(
            canonical_fingerprint_payload(&fingerprints),
            Err(SdpError::InvalidFingerprint)
        );
    }

    #[test]
    fn rejects_empty_fingerprint_payload() {
        assert_eq!(
            canonical_fingerprint_payload(&[]),
            Err(SdpError::InvalidFingerprint)
        );
    }

    #[test]
    fn rejects_duplicate_identity() {
        let input = format!("{OFFER}a=identity:ZGVm\r\n");
        assert_eq!(
            inspect_sdp(input.as_bytes()),
            Err(SdpError::DuplicateIdentity)
        );
    }

    #[test]
    fn rejects_missing_fingerprint() {
        assert_eq!(
            inspect_sdp(b"v=0\r\ns=-\r\n"),
            Err(SdpError::InvalidFingerprint)
        );
    }

    #[test]
    fn rejects_invalid_fingerprint_digest() {
        assert_eq!(
            inspect_sdp(b"v=0\r\na=fingerprint:sha-256 not-a-digest\r\n"),
            Err(SdpError::InvalidFingerprint)
        );
    }

    #[test]
    fn rejects_oversized_sdp() {
        let input = vec![b'x'; MAX_SDP_BYTES + 1];
        assert_eq!(inspect_sdp(&input), Err(SdpError::TooLarge));
    }

    #[test]
    fn rejects_non_utf8() {
        assert_eq!(inspect_sdp(&[0xff, 0xfe]), Err(SdpError::InvalidUtf8));
    }
}
