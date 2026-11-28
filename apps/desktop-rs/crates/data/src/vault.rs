use std::cell::Cell;
use std::io;

use crate::import::SecretId;
use crate::secrets::{MemorySecretStore, SecretError, SecretStore, account_of};

/// What a store backed by both a file and the keychain can fail on.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error("refusal.server.id")]
    ServerId,
    #[error("refusal.connection.kind")]
    ConnectionKind,
}

fn remove_if_present(path: &std::path::Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(failure) if failure.kind() != io::ErrorKind::NotFound => Err(failure),
        _ => Ok(()),
    }
}

/// Removes a record, its corrupt copy and its pre-migration copies.
pub fn remove_record(path: &std::path::Path) -> io::Result<()> {
    remove_if_present(path)?;
    remove_if_present(&crate::files::suffixed(path, ".corrupt"))?;

    crate::files::forget_copies(path)
}

/// Account token, connection tokens, sudo passwords and access keys, all on the OS keychain.
pub struct Vault {
    store: Box<dyn SecretStore>,
    run_only: MemorySecretStore,
    sealed: Cell<bool>,
}

impl Vault {
    pub fn new(store: Box<dyn SecretStore>) -> Self {
        Self {
            store,
            run_only: MemorySecretStore::default(),
            sealed: Cell::new(true),
        }
    }

    /// False once the keychain refused: what is kept from then on lasts for the run only.
    pub fn sealed(&self) -> bool {
        self.sealed.get()
    }

    /// Without a keychain the secret lives for the run only, never in a readable file.
    pub fn keep(&mut self, id: &SecretId, value: &str) -> Result<(), SecretError> {
        let account = account_of(id);

        match self.store.set(&account, value) {
            Err(SecretError::Unavailable) => {
                self.sealed.set(false);
                self.run_only.set(&account, value)
            }
            done => {
                self.run_only.delete(&account)?;
                done
            }
        }
    }

    pub fn secret(&self, id: &SecretId) -> Result<Option<String>, SecretError> {
        let account = account_of(id);

        if let Some(held) = self.run_only.get(&account)? {
            return Ok(Some(held));
        }

        match self.store.get(&account) {
            Err(SecretError::Unavailable) => {
                self.sealed.set(false);
                Ok(None)
            }
            read => read,
        }
    }

    /// In the keychain, so it outlives this run.
    pub fn kept(&self, id: &SecretId) -> bool {
        matches!(self.store.get(&account_of(id)), Ok(Some(_)))
    }

    pub fn forget(&mut self, id: &SecretId) -> Result<(), SecretError> {
        let account = account_of(id);
        self.run_only.delete(&account)?;

        match self.store.delete(&account) {
            Err(SecretError::Unavailable) => Ok(()),
            done => done,
        }
    }
}
