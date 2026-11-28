use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("the release key is not a base64 Ed25519 public key")]
    BadKey,
    #[error("the feed is unreadable")]
    BadFeed,
    #[error("no build for this system and chip")]
    NoBuild,
    #[error("{offered} is not newer than {current}")]
    NotNewer { offered: String, current: String },
    #[error("the download is {found} bytes, the feed says {expected}")]
    WrongSize { expected: u64, found: u64 },
    #[error("the download's sha256 differs from the feed's")]
    WrongDigest,
    #[error("the release key does not vouch for the download")]
    BadSignature,
    #[error("the file changed after verification")]
    Changed,
    #[error("the installer could not swap the new version in")]
    NotApplied,
}

/// Same bytes as `signedAppMessage` in `apps/desktop/scripts/release-artefacts.ts`.
pub fn signed_app_message(version: &str, os: &str, arch: &str, sha256: &str) -> Vec<u8> {
    format!("pupitre-app\n{version}\n{os}\n{arch}\n{sha256}\n").into_bytes()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Clone, Debug)]
pub struct ReleaseKey(VerifyingKey);

impl ReleaseKey {
    pub fn from_base64(encoded: &str) -> Result<Self, Refusal> {
        let raw = STANDARD
            .decode(encoded.trim())
            .map_err(|_| Refusal::BadKey)?;
        let bytes: [u8; 32] = raw.try_into().map_err(|_| Refusal::BadKey)?;

        VerifyingKey::from_bytes(&bytes)
            .map(Self)
            .map_err(|_| Refusal::BadKey)
    }

    pub fn holds(&self, message: &[u8], signature: &str) -> bool {
        let Ok(raw) = STANDARD.decode(signature.trim()) else {
            return false;
        };
        let Ok(bytes) = <[u8; 64]>::try_from(raw) else {
            return false;
        };

        self.0
            .verify_strict(message, &Signature::from_bytes(&bytes))
            .is_ok()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    pub(crate) fn signing_key() -> SigningKey {
        SigningKey::from_bytes(&[7; 32])
    }

    pub(crate) fn release_key() -> ReleaseKey {
        ReleaseKey::from_base64(&STANDARD.encode(signing_key().verifying_key().as_bytes()))
            .expect("test key")
    }

    pub(crate) fn sign(message: &[u8]) -> String {
        STANDARD.encode(signing_key().sign(message).to_bytes())
    }

    #[test]
    fn the_message_matches_the_publishing_script() {
        assert_eq!(
            signed_app_message("3.0.0", "macos", "arm64", "ab"),
            b"pupitre-app\n3.0.0\nmacos\narm64\nab\n".to_vec()
        );
    }

    #[test]
    fn digest_is_lowercase_hex() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn a_signature_holds_only_for_its_message() {
        let message = signed_app_message("3.0.0", "macos", "arm64", "ab");
        let signature = sign(&message);

        assert!(release_key().holds(&message, &signature));
        assert!(!release_key().holds(
            &signed_app_message("3.0.0", "linux", "arm64", "ab"),
            &signature
        ));
        assert!(!release_key().holds(&message, "not base64!"));
        assert!(!release_key().holds(&message, &STANDARD.encode([0; 10])));
    }

    #[test]
    fn a_malformed_key_is_refused() {
        assert_eq!(
            ReleaseKey::from_base64("short").err(),
            Some(Refusal::BadKey)
        );
        assert_eq!(
            ReleaseKey::from_base64(&STANDARD.encode([1; 31])).err(),
            Some(Refusal::BadKey)
        );
    }
}
