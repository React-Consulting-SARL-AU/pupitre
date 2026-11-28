use std::fmt;

use ed25519_compact::PublicKey;

use crate::verify::decode_padded;

/// Set by the release build, `PUPITRE_RELEASE_PUBLIC_KEY=<base64> cargo build`, as Go's `-X selfupdate.releasePublicKey` sets it.
const RELEASE_PUBLIC_KEY: Option<&str> = option_env!("PUPITRE_RELEASE_PUBLIC_KEY");

const PUBLIC_KEY_SIZE: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyError {
    /// A build without a release key: only the password-held line may place a binary then.
    Absent,
    Unreadable,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyError::Absent => f.write_str("no signing key is embedded in this agent"),
            KeyError::Unreadable => f.write_str("the embedded signing key is unreadable"),
        }
    }
}

impl std::error::Error for KeyError {}

pub fn embedded_public_key() -> Result<PublicKey, KeyError> {
    parse_public_key(RELEASE_PUBLIC_KEY.unwrap_or_default())
}

pub fn parse_public_key(encoded: &str) -> Result<PublicKey, KeyError> {
    if encoded.is_empty() {
        return Err(KeyError::Absent);
    }

    match decode_padded(encoded) {
        Some(raw) if raw.len() == PUBLIC_KEY_SIZE => PublicKey::from_slice(&raw).map_err(|_| KeyError::Unreadable),
        _ => Err(KeyError::Unreadable),
    }
}
