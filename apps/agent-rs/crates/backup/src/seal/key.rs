use std::collections::HashMap;
use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use contract::BACKUP;
use curve25519_dalek::MontgomeryPoint;
use regex::Regex;
use sha2::Sha256;

use super::{KEY_BYTES, SealError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub private_key: [u8; KEY_BYTES],
    pub recipient: String,
}

/// Mirrors packages/shared/src/backup/crypto.ts; both are held to contract/backup.fixtures.json.
pub fn derive(passphrase: &str, salt: &str, iterations: u32) -> Result<Identity, SealError> {
    let normalized = normalize(passphrase)?;
    let salt = STANDARD.decode(salt).map_err(|error| SealError::Salt(error.to_string()))?;

    let mut derived = vec![0; BACKUP.kdf.key_bytes];
    pbkdf2::pbkdf2_hmac::<Sha256>(normalized.as_bytes(), &salt, iterations, &mut derived);

    let recipient = recipient_of(&derived)?;
    let private_key = derived.try_into().map_err(|_| SealError::KeySize)?;

    Ok(Identity { private_key, recipient })
}

pub fn recipient_of(private: &[u8]) -> Result<String, SealError> {
    let key: [u8; KEY_BYTES] = private.try_into().map_err(|_| SealError::KeySize)?;

    Ok(STANDARD.encode(MontgomeryPoint::mul_base_clamped(key).to_bytes()))
}

pub fn decode_key(encoded: &str) -> Result<[u8; KEY_BYTES], SealError> {
    let raw = STANDARD.decode(encoded.trim()).map_err(|_| SealError::KeySize)?;

    raw.try_into().map_err(|_| SealError::KeySize)
}

static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{M}$").expect("a valid class"));

/// No NFC table here: Latin accents are composed, other marks refused rather than yield a wrong key.
pub fn normalize(passphrase: &str) -> Result<String, SealError> {
    let mut composed: Vec<char> = Vec::with_capacity(passphrase.len());

    for current in passphrase.trim().chars() {
        if !MARK.is_match(current.encode_utf8(&mut [0; 4])) {
            composed.push(current);

            continue;
        }

        let last = composed.last_mut().ok_or(SealError::Decomposed)?;
        *last = *COMPOSITIONS.get(&(*last, current)).ok_or(SealError::Decomposed)?;
    }

    Ok(composed.into_iter().collect())
}

const GRAVE: char = '\u{300}';
const ACUTE: char = '\u{301}';
const CIRCUMFLEX: char = '\u{302}';
const TILDE: char = '\u{303}';
const DIAERESIS: char = '\u{308}';
const RING: char = '\u{30A}';
const CARON: char = '\u{30C}';
const CEDILLA: char = '\u{327}';

static COMPOSITIONS: LazyLock<HashMap<(char, char), char>> = LazyLock::new(|| {
    let table: &[(char, char, u32)] = &[
        ('A', GRAVE, 0xC0),
        ('E', GRAVE, 0xC8),
        ('I', GRAVE, 0xCC),
        ('O', GRAVE, 0xD2),
        ('U', GRAVE, 0xD9),
        ('a', GRAVE, 0xE0),
        ('e', GRAVE, 0xE8),
        ('i', GRAVE, 0xEC),
        ('o', GRAVE, 0xF2),
        ('u', GRAVE, 0xF9),
        ('A', ACUTE, 0xC1),
        ('E', ACUTE, 0xC9),
        ('I', ACUTE, 0xCD),
        ('O', ACUTE, 0xD3),
        ('U', ACUTE, 0xDA),
        ('Y', ACUTE, 0xDD),
        ('a', ACUTE, 0xE1),
        ('e', ACUTE, 0xE9),
        ('i', ACUTE, 0xED),
        ('o', ACUTE, 0xF3),
        ('u', ACUTE, 0xFA),
        ('y', ACUTE, 0xFD),
        ('C', ACUTE, 0x106),
        ('c', ACUTE, 0x107),
        ('N', ACUTE, 0x143),
        ('n', ACUTE, 0x144),
        ('S', ACUTE, 0x15A),
        ('s', ACUTE, 0x15B),
        ('Z', ACUTE, 0x179),
        ('z', ACUTE, 0x17A),
        ('A', CIRCUMFLEX, 0xC2),
        ('E', CIRCUMFLEX, 0xCA),
        ('I', CIRCUMFLEX, 0xCE),
        ('O', CIRCUMFLEX, 0xD4),
        ('U', CIRCUMFLEX, 0xDB),
        ('a', CIRCUMFLEX, 0xE2),
        ('e', CIRCUMFLEX, 0xEA),
        ('i', CIRCUMFLEX, 0xEE),
        ('o', CIRCUMFLEX, 0xF4),
        ('u', CIRCUMFLEX, 0xFB),
        ('A', TILDE, 0xC3),
        ('N', TILDE, 0xD1),
        ('O', TILDE, 0xD5),
        ('a', TILDE, 0xE3),
        ('n', TILDE, 0xF1),
        ('o', TILDE, 0xF5),
        ('A', DIAERESIS, 0xC4),
        ('E', DIAERESIS, 0xCB),
        ('I', DIAERESIS, 0xCF),
        ('O', DIAERESIS, 0xD6),
        ('U', DIAERESIS, 0xDC),
        ('Y', DIAERESIS, 0x178),
        ('a', DIAERESIS, 0xE4),
        ('e', DIAERESIS, 0xEB),
        ('i', DIAERESIS, 0xEF),
        ('o', DIAERESIS, 0xF6),
        ('u', DIAERESIS, 0xFC),
        ('y', DIAERESIS, 0xFF),
        ('A', RING, 0xC5),
        ('a', RING, 0xE5),
        ('U', RING, 0x16E),
        ('u', RING, 0x16F),
        ('C', CEDILLA, 0xC7),
        ('c', CEDILLA, 0xE7),
        ('C', CARON, 0x10C),
        ('c', CARON, 0x10D),
        ('E', CARON, 0x11A),
        ('e', CARON, 0x11B),
        ('R', CARON, 0x158),
        ('r', CARON, 0x159),
        ('S', CARON, 0x160),
        ('s', CARON, 0x161),
        ('Z', CARON, 0x17D),
        ('z', CARON, 0x17E),
    ];

    table.iter().map(|&(base, mark, merged)| ((base, mark), char::from_u32(merged).expect("a Latin letter"))).collect()
});
