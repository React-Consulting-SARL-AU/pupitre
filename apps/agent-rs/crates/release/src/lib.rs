use std::collections::BTreeMap;
use std::fmt;
use std::sync::LazyLock;

use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use ed25519_compact::{KeyPair, SecretKey, Seed};
use gocompat::sprintf;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod tool;

pub use tool::{PRIVATE_KEY_VARIABLE, run};

pub const DEFAULT_CHANNEL: &str = "beta";
pub const BINARY_PREFIX: &str = "pupitred-linux-";
pub const KEY_PREFIX: &str = "agent/";
pub const SIGNATURE_CHARS: usize = 88;

pub const ARCHITECTURES: [&str; 2] = ["amd64", "arm64"];
pub const CHANNELS: [&str; 2] = ["stable", "beta"];

/// A deliberate copy of the agent's: a witness test compares them so neither half can drift alone.
const MESSAGE_NAME: &str = "pupitred";

const PRIVATE_KEY_SIZE: usize = 64;

/// base64.StdEncoding as Go decodes it: padding required, stray trailing bits tolerated.
const STD: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(DecodePaddingMode::RequireCanonical),
);

static SEMVER: LazyLock<Regex> = LazyLock::new(|| {
    gocompat::regex::must(
        r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$",
    )
});

/// A refusal of the release chain, worded as Go's fmt.Errorf worded it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn refused(text: impl Into<String>) -> Error {
    Error(text.into())
}

/// The app attaches these signatures to an update for a server out of the platform's reach.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub notes: Vec<String>,
    pub signatures: BTreeMap<String, String>,
}

/// The body of POST /admin/releases, field for field.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publication {
    pub version: String,
    pub arch: String,
    pub sha256: String,
    pub signature: String,
    pub r2_key: String,
    pub channel: String,
}

pub fn manifest_of(publications: &[Publication]) -> Result<Manifest, Error> {
    let Some(first) = publications.first() else {
        return Err(refused("no publication: nothing to describe to the app"));
    };

    let mut manifest = Manifest { version: first.version.clone(), notes: Vec::new(), signatures: BTreeMap::new() };

    for publication in publications {
        if publication.version != manifest.version {
            return Err(refused(sprintf!("two versions in the same publication: %s and %s", &manifest.version, &publication.version)));
        }

        manifest.signatures.insert(publication.arch.clone(), publication.signature.clone());
    }

    Ok(manifest)
}

pub fn signed_message(version: &str, arch: &str, fingerprint: &str) -> Vec<u8> {
    format!("{MESSAGE_NAME}\n{version}\n{arch}\n{fingerprint}\n").into_bytes()
}

pub fn fingerprint(binary: &[u8]) -> String {
    Sha256::digest(binary).iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn object_key(version: &str, arch: &str) -> String {
    format!("{KEY_PREFIX}{version}/{BINARY_PREFIX}{arch}")
}

fn unreadable_key() -> Error {
    refused("unreadable signing key: a base64 Ed25519 private key is expected")
}

/// Go's PrivateKey bytes: the seed, then the public half.
pub fn sign(private: &[u8], version: &str, arch: &str, channel: &str, binary: &[u8]) -> Result<Publication, Error> {
    check_version(version)?;
    check_arch(arch)?;
    let channel = resolve_channel(channel)?;

    let key = SecretKey::from_slice(private).map_err(|_| unreadable_key())?;

    if binary.is_empty() {
        return Err(refused("empty binary: nothing to sign"));
    }

    let fingerprint = fingerprint(binary);
    let signature = key.sign(signed_message(version, arch, &fingerprint), None);

    Ok(Publication {
        version: version.to_string(),
        arch: arch.to_string(),
        sha256: fingerprint,
        signature: STD.encode(signature.as_ref()),
        r2_key: object_key(version, arch),
        channel,
    })
}

/// Read from the built file so a binary is never signed for an architecture it was not compiled for.
pub fn arch_of(binary_path: &str) -> Result<String, Error> {
    let slashed = binary_path.replace('\\', "/");
    let name = base(&slashed);

    let Some(arch) = name.strip_prefix(BINARY_PREFIX) else {
        return Err(refused(sprintf!("%s: the expected name is %s<architecture>", name, BINARY_PREFIX)));
    };

    check_arch(arch)?;

    Ok(arch.to_string())
}

/// path.Base.
fn base(path: &str) -> &str {
    if path.is_empty() {
        return ".";
    }

    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/";
    }

    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

pub fn parse_private_key(encoded: &str) -> Result<Vec<u8>, Error> {
    match STD.decode(encoded.trim().replace(['\r', '\n'], "")) {
        Ok(raw) if raw.len() == PRIVATE_KEY_SIZE => Ok(raw),
        _ => Err(unreadable_key()),
    }
}

pub fn public_key_of(private: &[u8]) -> String {
    STD.encode(&private[PRIVATE_KEY_SIZE / 2..])
}

/// Base64 of the public key, then of the private one.
pub fn generate_key_pair() -> Result<(String, String), Error> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|error| refused(error.to_string()))?;

    let pair = KeyPair::from_seed(Seed::new(seed));

    Ok((STD.encode(pair.pk.as_ref()), STD.encode(pair.sk.as_ref())))
}

fn check_version(version: &str) -> Result<(), Error> {
    if !SEMVER.is_match(version) {
        return Err(refused(sprintf!("%q is not a semver version; the platform would refuse the publication", version)));
    }

    Ok(())
}

fn check_arch(arch: &str) -> Result<(), Error> {
    if ARCHITECTURES.contains(&arch) {
        return Ok(());
    }

    Err(refused(sprintf!("unknown architecture: %q, expected %s", arch, ARCHITECTURES.join(" or "))))
}

fn resolve_channel(channel: &str) -> Result<String, Error> {
    if channel.is_empty() {
        return Ok(DEFAULT_CHANNEL.to_string());
    }

    if CHANNELS.contains(&channel) {
        return Ok(channel.to_string());
    }

    Err(refused(sprintf!("unknown channel: %q, expected %s", channel, CHANNELS.join(" or "))))
}
