#![deny(unsafe_code)]

use std::fs::File;
use std::io::{self, Read};

use base64::Engine;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::{DecodePaddingMode, general_purpose};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

pub mod access;
mod handler;
mod http;
mod limiter;
mod page;
mod proxy;
mod serve;

pub use serve::{Log, serve};

pub const UNIT: &str = "pupitre-gate";

/// Only this folder of /etc/pupitre is visible to the gate's sandbox.
pub const DIR: &str = "/etc/pupitre/gate";
pub const ACCESS_PATH: &str = "/etc/pupitre/gate/access.json";
pub const ROUTES_PATH: &str = "/etc/pupitre/gate/routes.json";

pub const ADDRESS: &str = "127.0.0.1:8098";

pub const HEADER: &str = "Pupitre-Key";
pub const QUERY: &str = "pupitre_key";
pub const COOKIE: &str = "__Host-pupitre";
pub const IDENTITY_HEADER: &str = "Pupitre-Identity";
pub const LOGIN_PATH: &str = "/.pupitre/login";

const SECRET_BYTES: usize = 32;

const KEY_PREFIX: &str = "ppk_";
const KEY_ID_LENGTH: usize = 12;
const KEY_TAIL_LENGTH: usize = 32;

/// Go's RawURLEncoding, which reads a last character whose spare bits are set.
const COOKIE_ENCODING: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::URL_SAFE,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::RequireNone)
        .with_decode_allow_trailing_bits(true),
);

/// Projects None opens every project of the server, those added later included.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub projects: Option<Vec<String>>,
    #[serde(default)]
    pub created_at: String,
}

impl Key {
    pub fn opens(&self, project: &str) -> bool {
        self.projects.as_ref().is_none_or(|projects| projects.iter().any(|named| named == project))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Access {
    /// Signs the cookie that stands for a key once a browser has shown it.
    #[serde(default)]
    pub secret: String,
    #[serde(default, deserialize_with = "gocompat::json::nullable")]
    pub keys: Vec<Key>,
}

impl Access {
    pub fn find(&self, id: &str) -> Option<&Key> {
        self.keys.iter().find(|key| key.id == id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub upstream: String,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub protected: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routes {
    #[serde(default, deserialize_with = "gocompat::json::nullable")]
    pub routes: Vec<Route>,
}

pub fn key_id(key: &str) -> Option<&str> {
    let rest = key.strip_prefix(KEY_PREFIX)?;
    let (id, tail) = rest.split_at_checked(KEY_ID_LENGTH)?;
    let tail = tail.strip_prefix('_')?;

    let lower_alphanumeric = |part: &str| part.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    if tail.len() != KEY_TAIL_LENGTH || !lower_alphanumeric(id) || !lower_alphanumeric(tail) {
        return None;
    }

    Some(id)
}

pub fn hash(key: &str) -> String {
    hex(&Sha256::digest(key.as_bytes()))
}

pub fn new_secret() -> io::Result<String> {
    let mut raw = [0u8; SECRET_BYTES];
    File::open("/dev/urandom")?.read_exact(&mut raw)?;

    Ok(hex(&raw))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn same_hash(key: &str, stored: &str) -> bool {
    hash(key).as_bytes().ct_eq(stored.as_bytes()).into()
}

/// The hash is signed along: a revoked key re-created under the same id does not revive old cookies.
fn cookie_value(secret: &str, key: &Key) -> String {
    format!("{}.{}", key.id, general_purpose::URL_SAFE_NO_PAD.encode(cookie_mac(secret, key)))
}

fn cookie_mac(secret: &str, key: &Key) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes a key of any length");
    mac.update(format!("pupitre-gate-cookie:{}:{}", key.id, key.hash).as_bytes());

    mac.finalize().into_bytes().to_vec()
}

fn valid_cookie(secret: &str, key: &Key, signature: &str) -> bool {
    let Ok(decoded) = COOKIE_ENCODING.decode(signature) else {
        return false;
    };

    decoded.ct_eq(&cookie_mac(secret, key)).into()
}

#[cfg(test)]
mod tests;
