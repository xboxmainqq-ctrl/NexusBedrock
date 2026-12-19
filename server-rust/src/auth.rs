//! Minecraft client identity verification for NetherNet offers.
//!
//! JWT verification uses a caller-supplied, trusted JWKS document. This module
//! never follows token-provided key URLs and never fetches keys implicitly.

use std::fmt;

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use base64::Engine;
use p384::pkcs8::DecodePublicKey;
use rsa::pkcs1v15::{Signature as RsaSignature, VerifyingKey as RsaVerifyingKey};
use rsa::signature::Verifier;
use rsa::{BigUint, RsaPublicKey};
use serde::Deserialize;
use sha2::Sha256;

use crate::sdp::{self, ClientIdentity, Fingerprint};

const MAX_JWT_BYTES: usize = 32 * 1024;
const MAX_JWKS_BYTES: usize = 1024 * 1024;
const MAX_JWKS_KEYS: usize = 64;
const MIN_RSA_BITS: usize = 2048;
const MAX_RSA_BITS: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    InvalidJwt,
    UnsupportedAlgorithm,
    InvalidJwks,
    KeyNotFound,
    AmbiguousKey,
    InvalidSignature,
    InvalidClaims,
    Expired,
    NotYetValid,
    InvalidPublicKey,
    InvalidFingerprintSignature,
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for AuthError {}

#[derive(Deserialize)]
struct JwtHeader {
    alg: String,
    kid: String,
}

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct Jwk {
    kty: String,
    kid: String,
    n: String,
    e: String,
    #[serde(rename = "use")]
    key_use: Option<String>,
    alg: Option<String>,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: Audience,
    exp: u64,
    #[serde(default)]
    nbf: Option<u64>,
    cpk: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn contains(&self, expected: &str) -> bool {
        match self {
            Self::One(value) => value == expected,
            Self::Many(values) => values.iter().any(|value| value == expected),
        }
    }
}

fn decode_url_segment(value: &str) -> Result<Vec<u8>, AuthError> {
    URL_SAFE_NO_PAD
        .decode(value)
        .or_else(|_| {
            use base64::engine::general_purpose::URL_SAFE;
            URL_SAFE.decode(value)
        })
        .map_err(|_| AuthError::InvalidJwt)
}

fn trusted_rsa_key(jwks_json: &str, kid: &str) -> Result<RsaPublicKey, AuthError> {
    if jwks_json.len() > MAX_JWKS_BYTES {
        return Err(AuthError::InvalidJwks);
    }
    let jwks: Jwks = serde_json::from_str(jwks_json).map_err(|_| AuthError::InvalidJwks)?;
    if jwks.keys.is_empty() || jwks.keys.len() > MAX_JWKS_KEYS {
        return Err(AuthError::InvalidJwks);
    }

    let mut matching = jwks.keys.iter().filter(|key| {
        key.kid == kid
            && key.kty == "RSA"
            && key.key_use.as_deref().is_none_or(|value| value == "sig")
            && key.alg.as_deref().is_none_or(|value| value == "RS256")
    });
    let jwk = matching.next().ok_or(AuthError::KeyNotFound)?;
    if matching.next().is_some() {
        return Err(AuthError::AmbiguousKey);
    }

    let modulus = decode_url_segment(&jwk.n)?;
    let exponent = decode_url_segment(&jwk.e)?;
    let n = BigUint::from_bytes_be(&modulus);
    let e = BigUint::from_bytes_be(&exponent);
    let bits = n.bits() as usize;
    if !(MIN_RSA_BITS..=MAX_RSA_BITS).contains(&bits)
        || e < BigUint::from(3u8)
        || (&e % BigUint::from(2u8)) == BigUint::from(0u8)
    {
        return Err(AuthError::InvalidJwks);
    }
    RsaPublicKey::new(n, e).map_err(|_| AuthError::InvalidJwks)
}

/// Verify a Minecraft GameServerToken and its detached NetherNet fingerprint
/// assertion. The JWKS must come from a trusted Minecraft auth-service source;
/// expected issuer/audience and current Unix time are supplied by the caller.
/// Returns the validated P-384 SubjectPublicKeyInfo DER from the cpk claim.
pub fn verify_client_identity(
    identity: &ClientIdentity,
    fingerprints: &[Fingerprint],
    trusted_jwks_json: &str,
    expected_issuer: &str,
    expected_audience: &str,
    now_unix: u64,
) -> Result<Vec<u8>, AuthError> {
    if identity.token.len() > MAX_JWT_BYTES
        || expected_issuer.is_empty()
        || expected_audience.is_empty()
    {
        return Err(AuthError::InvalidJwt);
    }

    let mut parts = identity.token.split('.');
    let header_part = parts.next().ok_or(AuthError::InvalidJwt)?;
    let claims_part = parts.next().ok_or(AuthError::InvalidJwt)?;
    let signature_part = parts.next().ok_or(AuthError::InvalidJwt)?;
    if parts.next().is_some()
        || header_part.is_empty()
        || claims_part.is_empty()
        || signature_part.is_empty()
    {
        return Err(AuthError::InvalidJwt);
    }

    let header_bytes = decode_url_segment(header_part)?;
    let header: JwtHeader =
        serde_json::from_slice(&header_bytes).map_err(|_| AuthError::InvalidJwt)?;
    if header.alg != "RS256" {
        return Err(AuthError::UnsupportedAlgorithm);
    }
    let header_value: serde_json::Value =
        serde_json::from_slice(&header_bytes).map_err(|_| AuthError::InvalidJwt)?;
    if header_value.get("crit").is_some()
        || header_value.get("b64").is_some()
        || header_value.get("jku").is_some()
        || header_value.get("x5u").is_some()
        || header.kid.is_empty()
        || header.kid.len() > 256
    {
        return Err(AuthError::InvalidJwt);
    }

    let public_key = trusted_rsa_key(trusted_jwks_json, &header.kid)?;
    let signature_bytes = decode_url_segment(signature_part)?;
    let signature =
        RsaSignature::try_from(signature_bytes.as_slice()).map_err(|_| AuthError::InvalidJwt)?;
    let verifying_key = RsaVerifyingKey::<Sha256>::new(public_key);
    let signing_input = format!("{header_part}.{claims_part}");
    verifying_key
        .verify(signing_input.as_bytes(), &signature)
        .map_err(|_| AuthError::InvalidSignature)?;

    let claims_bytes = decode_url_segment(claims_part)?;
    let claims: Claims =
        serde_json::from_slice(&claims_bytes).map_err(|_| AuthError::InvalidClaims)?;
    if claims.iss != expected_issuer || !claims.aud.contains(expected_audience) {
        return Err(AuthError::InvalidClaims);
    }
    if claims.exp <= now_unix {
        return Err(AuthError::Expired);
    }
    if claims.nbf.is_some_and(|not_before| not_before > now_unix) {
        return Err(AuthError::NotYetValid);
    }

    // The identity provider domain is part of the authenticated envelope.
    let issuer_domain = expected_issuer
        .strip_prefix("https://")
        .unwrap_or(expected_issuer)
        .split('/')
        .next()
        .unwrap_or_default();
    if !identity.auth_domain.eq_ignore_ascii_case(issuer_domain) {
        return Err(AuthError::InvalidClaims);
    }

    let cpk_der = STANDARD
        .decode(&claims.cpk)
        .or_else(|_| STANDARD_NO_PAD.decode(&claims.cpk))
        .map_err(|_| AuthError::InvalidPublicKey)?;
    if p384::PublicKey::from_public_key_der(&cpk_der).is_err() {
        return Err(AuthError::InvalidPublicKey);
    }

    sdp::verify_detached_fingerprints_jws(&identity.fingerprints_jws, fingerprints, &cpk_der)
        .map_err(|_| AuthError::InvalidFingerprintSignature)?;

    Ok(cpk_der)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_complete_signed_client_identity() {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use p384::ecdsa::{
            signature::Signer as P384Signer, Signature as P384Signature,
            SigningKey as P384SigningKey,
        };
        use p384::pkcs8::EncodePublicKey;
        use rand::rngs::OsRng;
        use rsa::pkcs1v15::SigningKey as RsaSigningKey;
        use rsa::signature::Signer as RsaSigner;
        use rsa::traits::PublicKeyParts;

        let rsa_private = rsa::RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
        let rsa_public = rsa_private.to_public_key();
        let jwks = serde_json::json!({
            "keys": [{
                "kty": "RSA",
                "kid": "trusted-key",
                "use": "sig",
                "alg": "RS256",
                "n": URL_SAFE_NO_PAD.encode(rsa_public.n().to_bytes_be()),
                "e": URL_SAFE_NO_PAD.encode(rsa_public.e().to_bytes_be())
            }]
        })
        .to_string();

        let client_key = P384SigningKey::from_slice(&[7u8; 48]).unwrap();
        let client_public_der = client_key.verifying_key().to_public_key_der().unwrap();
        let fingerprint = Fingerprint {
            algorithm: "sha-256".into(),
            digest: "00:01:02:03:04:05:06:07:08:09:0A:0B:0C:0D:0E:0F:10:11:12:13:14:15:16:17:18:19:1A:1B:1C:1D:1E:1F".into(),
        };
        let canonical =
            sdp::canonical_fingerprint_payload(std::slice::from_ref(&fingerprint)).unwrap();
        let fp_header = URL_SAFE_NO_PAD.encode(br#"{"alg":"ES384"}"#);
        let fp_payload = URL_SAFE_NO_PAD.encode(canonical.as_bytes());
        let fp_input = format!("{fp_header}.{fp_payload}");
        let fp_signature: P384Signature = client_key.sign(fp_input.as_bytes());
        let detached = format!(
            "{fp_header}..{}",
            URL_SAFE_NO_PAD.encode(fp_signature.to_bytes())
        );

        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","kid":"trusted-key","typ":"JWT"}"#);
        let claims = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&serde_json::json!({
                "iss": "https://auth.example/",
                "aud": ["other", "game-server"],
                "exp": 2_000_000_000u64,
                "nbf": 1_800_000_000u64,
                "cpk": STANDARD.encode(client_public_der.as_bytes())
            }))
            .unwrap(),
        );
        let signing_input = format!("{header}.{claims}");
        let jwt_signer = RsaSigningKey::<Sha256>::new(rsa_private);
        let jwt_signature = jwt_signer.sign(signing_input.as_bytes());
        let token = format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(jwt_signature.to_vec())
        );

        let identity = ClientIdentity {
            auth_domain: "auth.example".into(),
            token,
            fingerprints_jws: detached,
        };
        let verified = verify_client_identity(
            &identity,
            &[fingerprint],
            &jwks,
            "https://auth.example/",
            "game-server",
            1_900_000_000,
        )
        .unwrap();
        assert_eq!(verified, client_public_der.as_bytes());
    }

    #[test]
    fn rejects_malformed_compact_jwt() {
        let identity = ClientIdentity {
            auth_domain: "auth.example".into(),
            token: "not-a-jwt".into(),
            fingerprints_jws: String::new(),
        };
        assert_eq!(
            verify_client_identity(
                &identity,
                &[],
                r#"{"keys":[]}"#,
                "https://auth.example/",
                "audience",
                1,
            ),
            Err(AuthError::InvalidJwt)
        );
    }

    #[test]
    fn rejects_oversized_jwks() {
        let result = trusted_rsa_key(&" ".repeat(MAX_JWKS_BYTES + 1), "key");
        assert_eq!(result, Err(AuthError::InvalidJwks));
    }

    #[test]
    fn audience_accepts_string_or_array() {
        assert!(Audience::One("game".into()).contains("game"));
        assert!(Audience::Many(vec!["other".into(), "game".into()]).contains("game"));
        assert!(!Audience::Many(vec!["other".into()]).contains("game"));
    }
}
