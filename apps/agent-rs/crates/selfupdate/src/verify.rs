use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use ed25519_compact::{PublicKey, Signature};
use sha2::{Digest, Sha256};

/// base64.StdEncoding as Go decodes it: padding required, stray trailing bits tolerated.
const PADDED: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(DecodePaddingMode::RequireCanonical),
);

/// base64.RawStdEncoding: the same alphabet without padding.
const RAW: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(DecodePaddingMode::RequireNone),
);

const SIGNATURE_SIZE: usize = 64;

/// Go's decoder skips the line breaks a pasted value may carry.
fn decode(engine: &GeneralPurpose, encoded: &str) -> Option<Vec<u8>> {
    let cleaned: String = encoded.chars().filter(|character| !matches!(character, '\r' | '\n')).collect();

    engine.decode(cleaned).ok()
}

pub(crate) fn decode_padded(encoded: &str) -> Option<Vec<u8>> {
    decode(&PADDED, encoded)
}

/// Binding version and arch refuses a genuine binary that is not the one asked for.
pub fn signed_message(version: &str, arch: &str, fingerprint: &str) -> Vec<u8> {
    format!("pupitred\n{version}\n{arch}\n{fingerprint}\n").into_bytes()
}

pub fn fingerprint(binary: &[u8]) -> String {
    Sha256::digest(binary).iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn decode_signature(encoded: &str) -> Result<Vec<u8>, String> {
    match decode_padded(encoded).or_else(|| decode(&RAW, encoded)) {
        Some(raw) if raw.len() == SIGNATURE_SIZE => Ok(raw),
        _ => Err("unreadable signature: a base64 Ed25519 signature is expected".to_string()),
    }
}

pub fn verify(key: &PublicKey, version: &str, arch: &str, fingerprint: &str, signature: &[u8]) -> bool {
    Signature::from_slice(signature).is_ok_and(|signature| key.verify(signed_message(version, arch, fingerprint), &signature).is_ok())
}
