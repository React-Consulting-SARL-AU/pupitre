use agent_client::agent_binary::sha256_hex;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, VerifyingKey};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseFingerprint {
    pub version: String,
    pub arch: String,
    pub sha256: String,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReleaseRefusal {
    #[error("the agent {version} does not match its published checksum")]
    Checksum { version: String },
    #[error("the agent {version} is not signed")]
    Unsigned { version: String },
    #[error("this app holds no release key")]
    Key,
    #[error("the signature of the agent {version} does not hold")]
    Signature { version: String },
}

/// Binds the digest to version and arch so an authentic binary for another machine is refused; mirrors Go's.
pub fn signed_message(version: &str, arch: &str, sha256: &str) -> Vec<u8> {
    format!("pupitred\n{version}\n{arch}\n{sha256}\n").into_bytes()
}

fn signature_holds(message: &[u8], signature: &str, public_key: &str) -> bool {
    let key = STANDARD
        .decode(public_key)
        .ok()
        .and_then(|raw| <[u8; 32]>::try_from(raw).ok())
        .and_then(|raw| VerifyingKey::from_bytes(&raw).ok());
    let signature = STANDARD
        .decode(signature)
        .ok()
        .and_then(|raw| Signature::from_slice(&raw).ok());

    match (key, signature) {
        (Some(key), Some(signature)) => key.verify_strict(message, &signature).is_ok(),
        _ => false,
    }
}

/// The release key is configuration: changing it repudiates every release published before it.
pub fn check_agent_release(
    bytes: &[u8],
    release: &ReleaseFingerprint,
    public_key: &str,
) -> Result<String, ReleaseRefusal> {
    let sha256 = sha256_hex(bytes);
    let version = release.version.clone();

    if !release.sha256.is_empty() && sha256 != release.sha256 {
        return Err(ReleaseRefusal::Checksum { version });
    }

    if release.signature.is_empty() {
        return Err(ReleaseRefusal::Unsigned { version });
    }

    if public_key.is_empty() {
        return Err(ReleaseRefusal::Key);
    }

    let message = signed_message(&release.version, &release.arch, &sha256);

    if !signature_holds(&message, &release.signature, public_key) {
        return Err(ReleaseRefusal::Signature { version });
    }

    Ok(sha256)
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;

    const BINARY: &[u8] = b"pupitred binary";

    fn signer() -> SigningKey {
        SigningKey::from_bytes(&[7; 32])
    }

    fn public_key() -> String {
        STANDARD.encode(signer().verifying_key().as_bytes())
    }

    fn release(arch: &str, signed_arch: &str) -> ReleaseFingerprint {
        let sha256 = sha256_hex(BINARY);
        let signature = signer().sign(&signed_message("2.7.0", signed_arch, &sha256));

        ReleaseFingerprint {
            version: "2.7.0".to_owned(),
            arch: arch.to_owned(),
            sha256,
            signature: STANDARD.encode(signature.to_bytes()),
        }
    }

    #[test]
    fn a_signed_release_for_this_machine_holds() {
        let release = release("amd64", "amd64");

        assert_eq!(
            check_agent_release(BINARY, &release, &public_key()),
            Ok(release.sha256.clone())
        );
    }

    #[test]
    fn an_authentic_binary_for_another_machine_is_refused() {
        assert_eq!(
            check_agent_release(BINARY, &release("amd64", "arm64"), &public_key()),
            Err(ReleaseRefusal::Signature {
                version: "2.7.0".to_owned()
            })
        );
    }

    #[test]
    fn altered_bytes_unsigned_releases_and_missing_keys_are_refused() {
        let signed = release("amd64", "amd64");
        let unsigned = ReleaseFingerprint {
            signature: String::new(),
            ..signed.clone()
        };

        assert_eq!(
            check_agent_release(b"other", &signed, &public_key()),
            Err(ReleaseRefusal::Checksum {
                version: "2.7.0".to_owned()
            })
        );
        assert_eq!(
            check_agent_release(BINARY, &unsigned, &public_key()),
            Err(ReleaseRefusal::Unsigned {
                version: "2.7.0".to_owned()
            })
        );
        assert_eq!(
            check_agent_release(BINARY, &signed, ""),
            Err(ReleaseRefusal::Key)
        );
        assert_eq!(
            check_agent_release(BINARY, &signed, "bm90IGEga2V5"),
            Err(ReleaseRefusal::Signature {
                version: "2.7.0".to_owned()
            })
        );
    }
}
