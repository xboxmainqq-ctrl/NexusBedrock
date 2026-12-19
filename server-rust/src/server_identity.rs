//! Self-signed operator identity for NetherNet SDP answers.
//!
//! The long-lived P-384 private key is loaded from a PKCS#8 DER file. It must
//! be provisioned outside the repository and backed up by the operator.

use std::{fmt, fs, path::Path};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use p384::ecdsa::{signature::Signer, Signature, SigningKey};
use p384::pkcs8::DecodePrivateKey;
use serde::Serialize;

use crate::sdp::{self, Fingerprint};

const IDENTITY_TOKEN_LIFETIME_SECS: u64 = 60;

#[derive(Debug)]
pub enum ServerIdentityError {
    ReadKey(std::io::Error),
    InvalidPrivateKey,
    InvalidFingerprints,
    Serialization,
}

impl fmt::Display for ServerIdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadKey(error) => write!(f, "cannot read operator key: {error}"),
            Self::InvalidPrivateKey => write!(f, "operator key is not a valid P-384 PKCS#8 key"),
            Self::InvalidFingerprints => write!(f, "invalid SDP fingerprint list"),
            Self::Serialization => write!(f, "cannot serialize server identity"),
        }
    }
}

impl std::error::Error for ServerIdentityError {}

#[derive(Serialize)]
struct PublicJwk<'a> {
    kty: &'static str,
    crv: &'static str,
    x: String,
    y: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    kid: Option<&'a str>,
}

#[derive(Serialize)]
struct ServerClaims<'a> {
    iat: u64,
    exp: u64,
    cpk: PublicJwk<'a>,
}

#[derive(Serialize)]
struct Assertion<'a> {
    token: &'a str,
    fingerprints: String,
}

#[derive(Serialize)]
struct IdentityProvider<'a> {
    domain: &'a str,
    protocol: &'static str,
}

#[derive(Serialize)]
struct IdentityEnvelope<'a> {
    idp: IdentityProvider<'a>,
    assertion: String,
}

/// A persistent operator identity. Keep its private key outside source control.
pub struct ServerIdentity {
    signing_key: SigningKey,
    domain: String,
}

impl ServerIdentity {
    /// Load a persistent P-384 private key from an unencrypted PKCS#8 DER file.
    /// The caller is responsible for restricting file permissions and backups.
    pub fn load_pkcs8_der(
        path: impl AsRef<Path>,
        domain: impl Into<String>,
    ) -> Result<Self, ServerIdentityError> {
        let der = fs::read(path).map_err(ServerIdentityError::ReadKey)?;
        let signing_key =
            SigningKey::from_pkcs8_der(&der).map_err(|_| ServerIdentityError::InvalidPrivateKey)?;
        let domain = domain.into();
        if domain.is_empty()
            || domain.len() > 255
            || domain.bytes().any(|b| b.is_ascii_whitespace())
        {
            return Err(ServerIdentityError::Serialization);
        }
        Ok(Self {
            signing_key,
            domain,
        })
    }

    /// Build the complete base64 identity value for one negotiated SDP answer.
    /// Fingerprints must come from the actual local WebRTC answer.
    pub fn identity_value(
        &self,
        fingerprints: &[Fingerprint],
        now_unix: u64,
    ) -> Result<String, ServerIdentityError> {
        let payload = sdp::canonical_fingerprint_payload(fingerprints)
            .map_err(|_| ServerIdentityError::InvalidFingerprints)?;

        let point = self.signing_key.verifying_key().to_encoded_point(false);
        let x = point.x().ok_or(ServerIdentityError::InvalidPrivateKey)?;
        let y = point.y().ok_or(ServerIdentityError::InvalidPrivateKey)?;
        let public_jwk = PublicJwk {
            kty: "EC",
            crv: "P-384",
            x: URL_SAFE_NO_PAD.encode(x),
            y: URL_SAFE_NO_PAD.encode(y),
            kid: None,
        };

        let header = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&serde_json::json!({"alg": "ES384", "typ": "JWT"}))
                .map_err(|_| ServerIdentityError::Serialization)?,
        );
        let claims = ServerClaims {
            iat: now_unix,
            exp: now_unix.saturating_add(IDENTITY_TOKEN_LIFETIME_SECS),
            cpk: public_jwk,
        };
        let claims = URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&claims).map_err(|_| ServerIdentityError::Serialization)?);
        let signing_input = format!("{header}.{claims}");
        let jwt_signature: Signature = self.signing_key.sign(signing_input.as_bytes());
        let token = format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(jwt_signature.to_bytes())
        );

        let fingerprint_header = URL_SAFE_NO_PAD.encode(br#"{"alg":"ES384"}"#);
        let fingerprint_payload = URL_SAFE_NO_PAD.encode(payload.as_bytes());
        let fingerprint_input = format!("{fingerprint_header}.{fingerprint_payload}");
        let fingerprint_signature: Signature = self.signing_key.sign(fingerprint_input.as_bytes());
        let detached = format!(
            "{fingerprint_header}..{}",
            URL_SAFE_NO_PAD.encode(fingerprint_signature.to_bytes())
        );

        let assertion = serde_json::to_string(&Assertion {
            token: &token,
            fingerprints: detached,
        })
        .map_err(|_| ServerIdentityError::Serialization)?;
        let envelope = IdentityEnvelope {
            idp: IdentityProvider {
                domain: &self.domain,
                protocol: "default",
            },
            assertion,
        };
        let envelope =
            serde_json::to_vec(&envelope).map_err(|_| ServerIdentityError::Serialization)?;
        Ok(base64::engine::general_purpose::STANDARD.encode(envelope))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::STANDARD;
    use p384::ecdsa::{signature::Verifier, VerifyingKey};
    use p384::pkcs8::EncodePrivateKey;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct TestEnvelope {
        assertion: String,
    }

    #[derive(Deserialize)]
    struct TestAssertion {
        token: String,
        fingerprints: String,
    }

    #[test]
    fn creates_self_signed_operator_identity_and_fingerprint_assertion() {
        let key = SigningKey::from_slice(&[2u8; 48]).unwrap();
        let der = key.to_pkcs8_der().unwrap();
        let identity = ServerIdentity {
            signing_key: SigningKey::from_pkcs8_der(der.as_bytes()).unwrap(),
            domain: "self".into(),
        };
        let fingerprints = vec![Fingerprint {
            algorithm: "sha-256".into(),
            digest: "00:01:02:03:04:05:06:07:08:09:0A:0B:0C:0D:0E:0F:10:11:12:13:14:15:16:17:18:19:1A:1B:1C:1D:1E:1F".into(),
        }];

        let encoded = identity
            .identity_value(&fingerprints, 1_800_000_000)
            .unwrap();
        let envelope: TestEnvelope =
            serde_json::from_slice(&STANDARD.decode(encoded).unwrap()).unwrap();
        let assertion: TestAssertion = serde_json::from_str(&envelope.assertion).unwrap();

        let mut jwt_parts = assertion.token.split('.');
        let header = jwt_parts.next().unwrap();
        let claims = jwt_parts.next().unwrap();
        let signature = URL_SAFE_NO_PAD.decode(jwt_parts.next().unwrap()).unwrap();
        assert!(jwt_parts.next().is_none());
        let claims: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
        assert_eq!(claims["iat"], 1_800_000_000);
        assert_eq!(claims["exp"], 1_800_000_060);
        assert_eq!(claims["cpk"]["kty"], "EC");
        assert_eq!(claims["cpk"]["crv"], "P-384");

        let public_key = VerifyingKey::from(identity.signing_key.verifying_key());
        let signature = Signature::from_slice(&signature).unwrap();
        public_key
            .verify(
                format!(
                    "{header}.{claims}",
                    claims = jwt_parts_placeholder(&assertion.token)
                )
                .as_bytes(),
                &signature,
            )
            .unwrap();

        let public_der = identity
            .signing_key
            .verifying_key()
            .to_public_key_der()
            .unwrap();
        sdp::verify_detached_fingerprints_jws(
            &assertion.fingerprints,
            &fingerprints,
            public_der.as_bytes(),
        )
        .unwrap();
    }

    fn jwt_parts_placeholder(token: &str) -> &str {
        token.split('.').nth(1).unwrap()
    }
}
