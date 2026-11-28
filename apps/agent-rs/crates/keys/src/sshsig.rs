use contract::KEY_APPROVAL_RULES;
use p256::ecdsa::signature::hazmat::PrehashVerifier;
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::encoding;
use crate::error::Error;

/// Kept out of schema.json: every string the contract exports ends up in the binary.
pub const APPROVAL_NAMESPACE: &str = "pupitre-key-approval";
pub const APPROVAL_HEADER: &str = "pupitre-key-approval-v1";

const ARMOR_BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";
const ARMOR_END: &str = "-----END SSH SIGNATURE-----";
const SSHSIG_MAGIC: &str = "SSHSIG";
const SSHSIG_VERSION: u32 = 1;
const ED25519_KEY_TYPE: &str = "ssh-ed25519";
const ECDSA_KEY_PREFIX: &str = "ecdsa-sha2-";
const ED25519_KEY_SIZE: usize = 32;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Envelope {
    pub public_key: Vec<u8>,
    pub namespace: String,
    pub hash: String,
    signature_type: String,
    signature: Vec<u8>,
}

pub fn verify_signature(armored: &str, namespace: &str, message: &[u8]) -> Result<Envelope, Error> {
    let envelope = parse_signature(armored)?;
    envelope.verify(namespace, message)?;

    Ok(envelope)
}

pub fn parse_signature(armored: &str) -> Result<Envelope, Error> {
    let blob = unarmor(armored)?;
    let rest = blob.strip_prefix(SSHSIG_MAGIC.as_bytes()).ok_or(Error::SignatureUnreadable)?;

    let mut body = Wire::new(rest);
    let version = body.uint32();
    let public_key = body.bytes().to_vec();
    let namespace = text(body.bytes());
    let reserved = body.bytes();
    let hash = text(body.bytes());
    let mut signature = Wire::new(body.bytes());

    let envelope = Envelope { public_key, namespace, hash, signature_type: text(signature.bytes()), signature: signature.bytes().to_vec() };

    if version != SSHSIG_VERSION || !reserved.is_empty() || !body.done() || !signature.done() {
        return Err(Error::SignatureUnreadable);
    }

    Ok(envelope)
}

impl Envelope {
    pub fn verify(&self, namespace: &str, message: &[u8]) -> Result<(), Error> {
        if self.namespace != namespace {
            return Err(Error::SignatureNamespace);
        }

        let digest = message_digest(&self.hash, message)?;
        let key = parse_public_key(&self.public_key)?;

        if self.signature_type != key.key_type {
            return Err(Error::SignatureInvalid);
        }

        if !key.verify(&signed_data(&self.namespace, &self.hash, &digest), &self.signature) {
            return Err(Error::SignatureInvalid);
        }

        Ok(())
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn unarmor(armored: &str) -> Result<Vec<u8>, Error> {
    let body = armored.trim().strip_prefix(ARMOR_BEGIN).and_then(|body| body.strip_suffix(ARMOR_END)).ok_or(Error::SignatureUnreadable)?;

    encoding::decode_strict(&body.split_whitespace().collect::<String>()).ok_or(Error::SignatureUnreadable)
}

fn message_digest(hash: &str, message: &[u8]) -> Result<Vec<u8>, Error> {
    if !KEY_APPROVAL_RULES.hashes.iter().any(|accepted| accepted == hash) {
        return Err(Error::SignatureHash);
    }

    match hash {
        "sha512" => Ok(Sha512::digest(message).to_vec()),
        "sha256" => Ok(Sha256::digest(message).to_vec()),
        _ => Err(Error::SignatureHash),
    }
}

/// Wrapped with the namespace, so a signature made for anything else never counts here.
fn signed_data(namespace: &str, hash: &str, digest: &[u8]) -> Vec<u8> {
    let mut data = SSHSIG_MAGIC.as_bytes().to_vec();

    for field in [namespace.as_bytes(), &[], hash.as_bytes(), digest] {
        append_string(&mut data, field);
    }

    data
}

fn append_string(data: &mut Vec<u8>, value: &[u8]) {
    data.extend_from_slice(&(value.len() as u32).to_be_bytes());
    data.extend_from_slice(value);
}

enum Verifying {
    Ed25519(ed25519_compact::PublicKey),
    P256(p256::ecdsa::VerifyingKey),
    P384(p384::ecdsa::VerifyingKey),
    P521(p521::ecdsa::VerifyingKey),
}

pub(crate) struct PublicKey {
    pub(crate) key_type: String,
    verifying: Verifying,
}

/// Only the types an approval admits; every field is exact and nothing may trail.
pub(crate) fn parse_public_key(blob: &[u8]) -> Result<PublicKey, Error> {
    let mut body = Wire::new(blob);
    let key_type = text(body.bytes());

    if !KEY_APPROVAL_RULES.key_types.contains(&key_type) {
        return Err(Error::KeyUnsupported);
    }

    if key_type == ED25519_KEY_TYPE {
        let point = body.bytes();
        if !body.done() || point.len() != ED25519_KEY_SIZE {
            return Err(Error::SignatureUnreadable);
        }

        let key = ed25519_compact::PublicKey::from_slice(point).map_err(|_| Error::SignatureUnreadable)?;

        return Ok(PublicKey { key_type, verifying: Verifying::Ed25519(key) });
    }

    let name = text(body.bytes());
    let point = body.bytes();
    if !body.done() || key_type != format!("{ECDSA_KEY_PREFIX}{name}") {
        return Err(Error::SignatureUnreadable);
    }

    let verifying = match name.as_str() {
        "nistp256" => uncompressed(point, 32).and_then(|point| p256::ecdsa::VerifyingKey::from_sec1_bytes(point).ok()).map(Verifying::P256),
        "nistp384" => uncompressed(point, 48).and_then(|point| p384::ecdsa::VerifyingKey::from_sec1_bytes(point).ok()).map(Verifying::P384),
        "nistp521" => uncompressed(point, 66).and_then(|point| p521::ecdsa::VerifyingKey::from_sec1_bytes(point).ok()).map(Verifying::P521),
        _ => None,
    };

    verifying.map(|verifying| PublicKey { key_type, verifying }).ok_or(Error::SignatureUnreadable)
}

/// ecdsa.ParseUncompressedPublicKey: the SEC 1 form OpenSSH writes, never a compressed one.
fn uncompressed(point: &[u8], field_size: usize) -> Option<&[u8]> {
    (point.len() == 1 + 2 * field_size && point[0] == 4).then_some(point)
}

impl PublicKey {
    fn verify(&self, data: &[u8], signature: &[u8]) -> bool {
        match &self.verifying {
            Verifying::Ed25519(key) => {
                ed25519_compact::Signature::from_slice(signature).is_ok_and(|signature| key.verify(data, &signature).is_ok())
            }
            Verifying::P256(key) => scalars(signature, 32)
                .and_then(|fixed| p256::ecdsa::Signature::from_slice(&fixed).ok())
                .is_some_and(|signature| key.verify_prehash(&Sha256::digest(data), &signature).is_ok()),
            Verifying::P384(key) => scalars(signature, 48)
                .and_then(|fixed| p384::ecdsa::Signature::from_slice(&fixed).ok())
                .is_some_and(|signature| key.verify_prehash(&Sha384::digest(data), &signature).is_ok()),
            Verifying::P521(key) => scalars(signature, 66)
                .and_then(|fixed| p521::ecdsa::Signature::from_slice(&fixed).ok())
                .is_some_and(|signature| key.verify_prehash(&Sha512::digest(data), &signature).is_ok()),
        }
    }
}

/// r and s of an SSH ECDSA signature, each left-padded to the field size; None past the field, as Go's Verify refuses them.
fn scalars(signature: &[u8], field_size: usize) -> Option<Vec<u8>> {
    let mut body = Wire::new(signature);
    let (r, s) = (mpint(body.bytes()), mpint(body.bytes()));
    if !body.done() {
        return None;
    }

    let mut fixed = vec![0; 2 * field_size];
    for (index, magnitude) in [r?, s?].into_iter().enumerate() {
        let end = (index + 1) * field_size;
        let start = end.checked_sub(magnitude.len()).filter(|start| *start >= index * field_size)?;
        fixed[start..end].copy_from_slice(magnitude);
    }

    Some(fixed)
}

/// Only the shortest positive form OpenSSH writes; its magnitude without the sign byte.
fn mpint(raw: &[u8]) -> Option<&[u8]> {
    if raw.is_empty() || raw[0] & 0x80 != 0 {
        return None;
    }

    if raw.len() > 1 && raw[0] == 0 && raw[1] & 0x80 == 0 {
        return None;
    }

    Some(if raw.len() > 1 && raw[0] == 0 { &raw[1..] } else { raw })
}

/// One short read breaks it for good.
struct Wire<'a> {
    rest: &'a [u8],
    broken: bool,
}

impl<'a> Wire<'a> {
    fn new(rest: &'a [u8]) -> Wire<'a> {
        Wire { rest, broken: false }
    }

    fn uint32(&mut self) -> u32 {
        if self.broken || self.rest.len() < 4 {
            self.broken = true;

            return 0;
        }

        let (head, rest) = self.rest.split_at(4);
        self.rest = rest;

        u32::from_be_bytes([head[0], head[1], head[2], head[3]])
    }

    fn bytes(&mut self) -> &'a [u8] {
        let length = self.uint32() as usize;
        if self.broken || length > self.rest.len() {
            self.broken = true;

            return &[];
        }

        let (value, rest) = self.rest.split_at(length);
        self.rest = rest;

        value
    }

    fn done(&self) -> bool {
        !self.broken && self.rest.is_empty()
    }
}
