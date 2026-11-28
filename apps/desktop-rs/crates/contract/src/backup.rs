use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use curve25519_dalek::montgomery::MontgomeryPoint;
use hkdf::Hkdf;
use sha2::Sha256;
use unicode_normalization::UnicodeNormalization;

use std::sync::LazyLock;

use regex::Regex;

use crate::schema::{
    BACKUP_CHUNK_BYTES, BACKUP_HEADER_BYTES, BACKUP_INFO, BACKUP_KDF_ITERATIONS,
    BACKUP_KDF_KEY_BYTES, BACKUP_KDF_SALT_BYTES, BACKUP_MAGIC, BACKUP_MAX_CHUNK_BYTES,
    BACKUP_MIN_CHUNK_BYTES, BACKUP_TAG_BYTES,
};

pub use crate::schema::{BACKUP_NAME_MAX, BACKUP_NAME_PATTERN};

const KEY_BYTES: usize = BACKUP_KDF_KEY_BYTES as usize;

static BACKUP_NAME: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(BACKUP_NAME_PATTERN).ok());

/// The name a person gives a backup: no control character, no space at either end, at most the bound.
pub fn is_backup_name(name: &str) -> bool {
    name.encode_utf16().count() <= BACKUP_NAME_MAX
        && BACKUP_NAME
            .as_ref()
            .is_some_and(|regex| regex.is_match(name))
}

/// A fresh salt of the contract's length, from the caller's randomness.
pub fn draw_backup_salt(random: &mut dyn FnMut(&mut [u8])) -> Vec<u8> {
    let mut salt = vec![0u8; BACKUP_KDF_SALT_BYTES as usize];

    random(&mut salt);
    salt
}

const NONCE_PREFIX_BYTES: usize = 8;

const FINAL: &[u8] = &[1];

const NOT_FINAL: &[u8] = &[0];

/// The private key leaves the laptop only on the secret line of a restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupIdentity {
    pub private_key: [u8; KEY_BYTES],
    pub recipient: [u8; KEY_BYTES],
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct BackupOpenError(pub &'static str);

pub fn normalize_passphrase(passphrase: &str) -> String {
    passphrase.trim().nfc().collect()
}

pub fn recipient_of(private_key: &[u8; KEY_BYTES]) -> [u8; KEY_BYTES] {
    MontgomeryPoint::mul_base_clamped(*private_key).to_bytes()
}

pub fn derive_backup_identity(passphrase: &str, salt: &[u8], iterations: u32) -> BackupIdentity {
    let mut private_key = [0u8; KEY_BYTES];

    pbkdf2::pbkdf2_hmac::<Sha256>(
        normalize_passphrase(passphrase).as_bytes(),
        salt,
        iterations,
        &mut private_key,
    );

    BackupIdentity {
        recipient: recipient_of(&private_key),
        private_key,
    }
}

/// The iterations the contract sets for a passphrase typed today.
pub fn default_iterations() -> u32 {
    u32::try_from(BACKUP_KDF_ITERATIONS).unwrap_or(u32::MAX)
}

fn chunk_cipher(
    private_key: &[u8; KEY_BYTES],
    public: &[u8; KEY_BYTES],
    header: &[u8],
) -> Aes256Gcm {
    let shared = MontgomeryPoint(*public)
        .mul_clamped(*private_key)
        .to_bytes();
    let mut key = [0u8; KEY_BYTES];

    // The info is a constant and the length a valid HKDF output: expansion cannot fail.
    let _ = Hkdf::<Sha256>::new(Some(header), &shared).expand(BACKUP_INFO.as_bytes(), &mut key);

    Aes256Gcm::new(&key.into())
}

fn nonce_of(prefix: &[u8], counter: u32) -> [u8; 12] {
    let mut nonce = [0u8; 12];

    nonce[..NONCE_PREFIX_BYTES].copy_from_slice(prefix);
    nonce[NONCE_PREFIX_BYTES..].copy_from_slice(&counter.to_be_bytes());

    nonce
}

pub struct SealOptions {
    pub ephemeral_private_key: [u8; KEY_BYTES],
    pub nonce_prefix: [u8; NONCE_PREFIX_BYTES],
    pub chunk_bytes: u32,
}

impl SealOptions {
    /// Fresh randomness for the ephemeral key and the nonces, the contract's chunk size.
    pub fn drawn(random: &mut dyn FnMut(&mut [u8])) -> Self {
        let mut ephemeral_private_key = [0u8; KEY_BYTES];
        let mut nonce_prefix = [0u8; NONCE_PREFIX_BYTES];

        random(&mut ephemeral_private_key);
        random(&mut nonce_prefix);

        Self {
            ephemeral_private_key,
            nonce_prefix,
            chunk_bytes: u32::try_from(BACKUP_CHUNK_BYTES).unwrap_or(u32::MAX),
        }
    }
}

pub fn seal_backup(
    plaintext: &[u8],
    recipient: &[u8; KEY_BYTES],
    options: &SealOptions,
) -> Vec<u8> {
    let header_bytes = BACKUP_HEADER_BYTES as usize;
    let mut header = vec![0u8; header_bytes];

    header[..8].copy_from_slice(BACKUP_MAGIC.as_bytes());
    header[8..40].copy_from_slice(&recipient_of(&options.ephemeral_private_key));
    header[40..48].copy_from_slice(&options.nonce_prefix);
    header[48..52].copy_from_slice(&options.chunk_bytes.to_be_bytes());

    let cipher = chunk_cipher(&options.ephemeral_private_key, recipient, &header);
    let chunk_bytes = options.chunk_bytes as usize;
    let full = plaintext.len() / chunk_bytes;
    let mut sealed = header;

    for counter in 0..=full {
        let start = counter * chunk_bytes;
        let last = counter == full;
        let end = if last {
            plaintext.len()
        } else {
            start + chunk_bytes
        };
        let nonce = nonce_of(&options.nonce_prefix, counter as u32);
        let payload = Payload {
            msg: &plaintext[start..end],
            aad: if last { FINAL } else { NOT_FINAL },
        };

        // AES-GCM only refuses inputs beyond 64 GiB, which no chunk reaches.
        if let Ok(chunk) = cipher.encrypt(Nonce::from_slice(&nonce), payload) {
            sealed.extend_from_slice(&chunk);
        }
    }

    sealed
}

pub fn open_backup(
    container: &[u8],
    private_key: &[u8; KEY_BYTES],
) -> Result<Vec<u8>, BackupOpenError> {
    let header_bytes = BACKUP_HEADER_BYTES as usize;
    let tag_bytes = BACKUP_TAG_BYTES as usize;

    if container.len() < header_bytes {
        return Err(BackupOpenError("the file is shorter than a backup header"));
    }

    let header = &container[..header_bytes];

    if &header[..8] != BACKUP_MAGIC.as_bytes() {
        return Err(BackupOpenError("the file is not a Pupitre backup"));
    }

    let chunk_bytes = u32::from_be_bytes([header[48], header[49], header[50], header[51]]);

    if u64::from(chunk_bytes) < BACKUP_MIN_CHUNK_BYTES
        || u64::from(chunk_bytes) > BACKUP_MAX_CHUNK_BYTES
    {
        return Err(BackupOpenError("the chunk size is out of bounds"));
    }

    let mut ephemeral = [0u8; KEY_BYTES];
    ephemeral.copy_from_slice(&header[8..40]);

    let cipher = chunk_cipher(private_key, &ephemeral, header);
    let sealed_bytes = chunk_bytes as usize + tag_bytes;
    let mut opened = Vec::new();
    let mut offset = header_bytes;
    let mut counter: u32 = 0;

    while offset < container.len() {
        let end = (offset + sealed_bytes).min(container.len());
        let last = end == container.len();
        let chunk = &container[offset..end];

        if chunk.len() < tag_bytes {
            return Err(BackupOpenError("a chunk is shorter than its tag"));
        }

        let nonce = nonce_of(&header[40..48], counter);
        let payload = Payload {
            msg: chunk,
            aad: if last { FINAL } else { NOT_FINAL },
        };
        let plain = cipher
            .decrypt(Nonce::from_slice(&nonce), payload)
            .map_err(|_| {
                BackupOpenError("a chunk does not open: wrong key, or the file was altered or cut")
            })?;

        opened.extend_from_slice(&plain);
        counter += 1;
        offset = end;
    }

    if counter == 0 {
        return Err(BackupOpenError("the file ends after its header"));
    }

    Ok(opened)
}
