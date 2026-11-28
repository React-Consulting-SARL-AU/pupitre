use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD_NO_PAD};

/// base64.StdEncoding: unlike the crate's STANDARD, Go lets the unused bits of the last symbol be set.
const LENIENT: GeneralPurpose = GeneralPurpose::new(&STANDARD, GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true));

pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    LENIENT.decode(text).ok()
}

/// base64.StdEncoding.Strict().
pub(crate) fn decode_strict(text: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

/// base64.RawStdEncoding.
pub(crate) fn encode_raw(bytes: &[u8]) -> String {
    STANDARD_NO_PAD.encode(bytes)
}
