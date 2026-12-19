//! Bounded SDP inspection helpers for the NetherNet signaling layer.
//!
//! This module does not authenticate identity assertions. It only extracts
//! the exact inputs that a later cryptographic verifier must validate.

use std::fmt;

pub const MAX_SDP_BYTES: usize = 256 * 1024;
const MAX_FINGERPRINTS: usize = 16;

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
}

impl fmt::Display for SdpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for SdpError {}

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
        if algorithm.is_empty()
            || !algorithm
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || digest.is_empty()
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b':')
        {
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
                || !digest
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() || byte == b':')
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

    const OFFER: &str = "v=0\r\ns=-\r\na=fingerprint:sha-256 aa:bb:01\r\na=identity:YWJj\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n";

    #[test]
    fn extracts_identity_and_fingerprint_and_strips_identity() {
        let parsed = inspect_sdp(OFFER.as_bytes()).unwrap();
        assert_eq!(parsed.identity.as_deref(), Some("YWJj"));
        assert_eq!(parsed.fingerprints[0].algorithm, "sha-256");
        assert_eq!(parsed.fingerprints[0].digest, "AA:BB:01");
        assert!(!parsed.without_identity.contains("a=identity:"));
        assert!(parsed.without_identity.contains("a=fingerprint:"));
    }

    #[test]
    fn fingerprint_payload_uses_canonical_json() {
        let fingerprints = vec![Fingerprint {
            algorithm: "SHA-256".to_owned(),
            digest: "aa:bb:01".to_owned(),
        }];
        assert_eq!(
            canonical_fingerprint_payload(&fingerprints).unwrap(),
            r#"{"fingerprint":[{"algorithm":"sha-256","digest":"AA:BB:01"}]}"#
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
