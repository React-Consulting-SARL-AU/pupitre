use std::collections::HashMap;

use crate::import::{SecretId, SecretSink};

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum SecretError {
    #[error("no keychain on this computer")]
    Unavailable,
    #[error("{0}")]
    Keychain(String),
}

/// One OS keychain item per secret, named by account under the app's service; `Send` so the vault serves background calls.
pub trait SecretStore: Send {
    fn get(&self, account: &str) -> Result<Option<String>, SecretError>;
    fn set(&mut self, account: &str, value: &str) -> Result<(), SecretError>;
    fn delete(&mut self, account: &str) -> Result<(), SecretError>;
}

/// Without a keychain secrets last until quit, as Electron's vaults did; also the fake for tests.
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    held: HashMap<String, String>,
}

impl SecretStore for MemorySecretStore {
    fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
        Ok(self.held.get(account).cloned())
    }

    fn set(&mut self, account: &str, value: &str) -> Result<(), SecretError> {
        self.held.insert(account.to_owned(), value.to_owned());

        Ok(())
    }

    fn delete(&mut self, account: &str) -> Result<(), SecretError> {
        self.held.remove(account);

        Ok(())
    }
}

pub struct KeyringSecretStore {
    service: String,
}

impl KeyringSecretStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, account: &str) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(&self.service, account).map_err(keychain_error)
    }
}

fn keychain_error(failure: keyring::Error) -> SecretError {
    match failure {
        keyring::Error::PlatformFailure(_) | keyring::Error::NoStorageAccess(_) => {
            SecretError::Unavailable
        }
        other => SecretError::Keychain(other.to_string()),
    }
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
        match self.entry(account)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(failure) => Err(keychain_error(failure)),
        }
    }

    fn set(&mut self, account: &str, value: &str) -> Result<(), SecretError> {
        self.entry(account)?
            .set_password(value)
            .map_err(keychain_error)
    }

    fn delete(&mut self, account: &str) -> Result<(), SecretError> {
        match self.entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(failure) => Err(keychain_error(failure)),
        }
    }
}

/// Keychain account names; a change here strands every secret already stored.
pub fn account_of(id: &SecretId) -> String {
    match id {
        SecretId::AccountToken => "account.token".to_owned(),
        SecretId::ConnectionToken(kind) => format!("connection.{kind}"),
        SecretId::SudoPassword(server) => format!("sudo.{server}"),
        SecretId::AccessKey { server, key } => format!("access.{server}.{key}"),
    }
}

/// The importer's sink: what it unseals goes straight into the new app's keychain.
pub struct StoreSink<'a> {
    pub store: &'a mut dyn SecretStore,
}

impl SecretSink for StoreSink<'_> {
    fn has(&self, id: &SecretId) -> bool {
        matches!(self.store.get(&account_of(id)), Ok(Some(_)))
    }

    fn put(&mut self, id: SecretId, value: String) -> Result<(), String> {
        self.store
            .set(&account_of(&id), &value)
            .map_err(|failure| failure.to_string())
    }
}
