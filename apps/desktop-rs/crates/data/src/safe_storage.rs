use std::cell::OnceCell;

use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::Value;
use sha1::Sha1;

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;

const V10: &[u8] = b"v10";
const V11: &[u8] = b"v11";
const SALT: &[u8] = b"saltysalt";
const IV: [u8; 16] = [b' '; 16];
const MAC_ITERATIONS: u32 = 1003;
const LINUX_ITERATIONS: u32 = 1;
const LINUX_BASIC_PASSWORD: &str = "peanuts";
const GCM_NONCE: usize = 12;
const DPAPI_PREFIX: &[u8] = b"DPAPI";

#[derive(Debug, Clone, thiserror::Error, PartialEq)]
pub enum UnsealError {
    #[error("no \"{app_name} Safe Storage\" password on this computer")]
    NoPassword { app_name: String },
    #[error("the value does not carry a prefix this system seals with")]
    UnknownPrefix,
    #[error("the value does not decrypt with this computer's key")]
    WrongKey,
    #[error("Local State gave no key this account can unprotect")]
    NoWindowsKey,
}

/// The password Electron's `safeStorage` derived its key from (macOS Keychain, Linux Secret Service); the real one may prompt, so tests pass a fake.
pub trait SafeStoragePasswords {
    fn password(&self, app_name: &str) -> Option<String>;
}

/// Windows `CryptUnprotectData` for the current user; tests pass a fake.
pub trait Dpapi {
    fn unprotect(&self, sealed: &[u8]) -> Option<Vec<u8>>;
}

/// Chromium's `OSCrypt` as Electron's `safeStorage` uses it, for the scheme each system wrote.
pub enum Scheme<'a> {
    /// `v10`: AES-128-CBC under a key derived from the Keychain's "<app> Safe Storage" password.
    Mac {
        passwords: &'a dyn SafeStoragePasswords,
        app_name: String,
    },
    /// `v10` sealed without a keyring (fixed password), `v11` with a password kept in the Secret Service.
    Linux {
        passwords: Option<&'a dyn SafeStoragePasswords>,
        app_name: String,
    },
    /// `v10`: AES-256-GCM under the key `Local State` keeps, itself sealed by DPAPI.
    Windows { key: Option<[u8; 32]> },
}

/// Asks for the password once per import: each Keychain read may prompt.
pub struct ElectronUnsealer<'a> {
    scheme: Scheme<'a>,
    password: OnceCell<Result<String, UnsealError>>,
}

fn cbc_open(key: [u8; 16], body: &[u8]) -> Result<Vec<u8>, UnsealError> {
    let mut buffer = body.to_vec();
    let plain = Aes128CbcDec::new(&key.into(), &IV.into())
        .decrypt_padded_mut::<Pkcs7>(&mut buffer)
        .map_err(|_| UnsealError::WrongKey)?;

    Ok(plain.to_vec())
}

fn gcm_open(key: &[u8; 32], body: &[u8]) -> Result<Vec<u8>, UnsealError> {
    if body.len() < GCM_NONCE {
        return Err(UnsealError::WrongKey);
    }

    let (nonce, sealed) = body.split_at(GCM_NONCE);

    Aes256Gcm::new(key.into())
        .decrypt(Nonce::from_slice(nonce), sealed)
        .map_err(|_| UnsealError::WrongKey)
}

impl<'a> ElectronUnsealer<'a> {
    pub fn new(scheme: Scheme<'a>) -> Self {
        Self {
            scheme,
            password: OnceCell::new(),
        }
    }

    fn password(
        &self,
        passwords: Option<&dyn SafeStoragePasswords>,
        app_name: &str,
    ) -> Result<String, UnsealError> {
        self.password
            .get_or_init(|| {
                passwords
                    .and_then(|passwords| passwords.password(app_name))
                    .ok_or_else(|| UnsealError::NoPassword {
                        app_name: app_name.to_owned(),
                    })
            })
            .clone()
    }

    pub fn unseal(&self, sealed: &[u8]) -> Result<String, UnsealError> {
        let plain = match (&self.scheme, sealed.get(..3)) {
            (
                Scheme::Mac {
                    passwords,
                    app_name,
                },
                Some(V10),
            ) => cbc_open(
                derive_key(&self.password(Some(*passwords), app_name)?, MAC_ITERATIONS),
                &sealed[3..],
            )?,
            (Scheme::Linux { .. }, Some(V10)) => cbc_open(
                derive_key(LINUX_BASIC_PASSWORD, LINUX_ITERATIONS),
                &sealed[3..],
            )?,
            (
                Scheme::Linux {
                    passwords,
                    app_name,
                },
                Some(V11),
            ) => cbc_open(
                derive_key(&self.password(*passwords, app_name)?, LINUX_ITERATIONS),
                &sealed[3..],
            )?,
            (Scheme::Windows { key }, Some(V10)) => {
                gcm_open(key.as_ref().ok_or(UnsealError::NoWindowsKey)?, &sealed[3..])?
            }
            _ => return Err(UnsealError::UnknownPrefix),
        };

        String::from_utf8(plain).map_err(|_| UnsealError::WrongKey)
    }
}

pub fn derive_key(password: &str, iterations: u32) -> [u8; 16] {
    let mut key = [0u8; 16];
    pbkdf2::pbkdf2_hmac::<Sha1>(password.as_bytes(), SALT, iterations, &mut key);

    key
}

/// The AES key Windows Chromium keeps base64-encoded in `Local State` under `os_crypt.encrypted_key`.
pub fn windows_master_key(local_state: &str, dpapi: &dyn Dpapi) -> Option<[u8; 32]> {
    let state: Value = serde_json::from_str(local_state).ok()?;
    let encoded = state.get("os_crypt")?.get("encrypted_key")?.as_str()?;
    let sealed = BASE64.decode(encoded).ok()?;
    let key = dpapi.unprotect(sealed.strip_prefix(DPAPI_PREFIX)?)?;

    key.try_into().ok()
}
