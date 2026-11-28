use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use contract::{AgentStateKey, KeyApproval};
use ed25519_compact::{KeyPair, Seed};
use keys::Key;
use sha2::{Digest, Sha512};
use time::OffsetDateTime;

pub const SERVER_ID: &str = "cm0k2x9q80000a1b2c3d4e5f6";
pub const OTHER_SERVER: &str = "cz9y8x7w6v5u4t3s2r1q0p9o8";
pub const JORDAN: &str = "Xq3v9LmN2pR7tY5wZ8aB1cD4";

/// A device of the owner's: an ed25519 key drawn from one repeated byte.
pub struct Device {
    pair: KeyPair,
    pub line: String,
}

pub fn device(seed: u8) -> Device {
    let pair = KeyPair::from_seed(Seed::new([seed; 32]));
    let blob = wire(&wire(&[], b"ssh-ed25519"), pair.pk.as_ref());

    Device { pair, line: format!("ssh-ed25519 {}", STANDARD.encode(blob)) }
}

pub fn laptop() -> Device {
    device(1)
}

pub fn desktop() -> Device {
    device(2)
}

pub fn phone() -> Device {
    device(3)
}

impl Device {
    pub fn key(&self) -> Key {
        keys::parse_approved(&self.line).unwrap()
    }

    pub fn fingerprint(&self) -> String {
        self.key().fingerprint()
    }

    pub fn approves(&self, other: &Device, at: OffsetDateTime) -> KeyApproval {
        self.approves_on(SERVER_ID, other, at)
    }

    pub fn approves_on(&self, server: &str, other: &Device, at: OffsetDateTime) -> KeyApproval {
        let mut approval = KeyApproval {
            server_id: server.to_string(),
            public_key: other.line.clone(),
            user_id: JORDAN.to_string(),
            issued_at: gocompat::time::rfc3339(at),
            signer: self.fingerprint(),
            signature: String::new(),
        };

        let digest = Sha512::digest(keys::approval_message(&approval));
        let mut signed = b"SSHSIG".to_vec();
        for field in [keys::APPROVAL_NAMESPACE.as_bytes(), b"", b"sha512", digest.as_slice()] {
            signed = wire(&signed, field);
        }

        let public_blob = STANDARD.decode(self.line.split_whitespace().nth(1).unwrap()).unwrap();
        let signature = wire(&wire(&[], b"ssh-ed25519"), self.pair.sk.sign(&signed, None).as_ref());

        let mut blob = b"SSHSIG".to_vec();
        blob.extend_from_slice(&1u32.to_be_bytes());
        for field in [public_blob.as_slice(), keys::APPROVAL_NAMESPACE.as_bytes(), b"", b"sha512", signature.as_slice()] {
            blob = wire(&blob, field);
        }

        let encoded = STANDARD.encode(blob);
        let lines: Vec<&str> = encoded.as_bytes().chunks(70).map(|chunk| std::str::from_utf8(chunk).unwrap()).collect();

        approval.signature = format!("-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n", lines.join("\n"));

        approval
    }
}

fn wire(data: &[u8], value: &[u8]) -> Vec<u8> {
    let mut wired = data.to_vec();
    wired.extend_from_slice(&(value.len() as u32).to_be_bytes());
    wired.extend_from_slice(value);

    wired
}

pub fn asked(device: &Device, approvals: Vec<KeyApproval>) -> AgentStateKey {
    AgentStateKey {
        public_key: device.line.clone(),
        user_id: JORDAN.to_string(),
        device_id: "device".to_string(),
        approvals: Some(approvals),
    }
}
