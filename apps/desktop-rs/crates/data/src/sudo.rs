use crate::import::SecretId;
use crate::servers::is_server_id;
use crate::vault::{StoreError, Vault};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SudoPasswordState {
    pub held: bool,
    /// In the keychain: it outlives this run.
    pub kept: bool,
}

fn id_of(server_id: &str) -> Option<SecretId> {
    is_server_id(server_id).then(|| SecretId::SudoPassword(server_id.to_owned()))
}

/// The `dev` account's sudo password per server; without a keychain it lives for the run only.
pub struct SudoVault<'a> {
    pub vault: &'a mut Vault,
}

impl SudoVault<'_> {
    pub fn keep(&mut self, server_id: &str, password: &str) -> Result<(), StoreError> {
        let id = id_of(server_id).ok_or(StoreError::ServerId)?;

        Ok(self.vault.keep(&id, password)?)
    }

    pub fn password(&self, server_id: &str) -> Result<Option<String>, StoreError> {
        match id_of(server_id) {
            Some(id) => Ok(self.vault.secret(&id)?),
            None => Ok(None),
        }
    }

    pub fn state(&self, server_id: &str) -> Result<SudoPasswordState, StoreError> {
        let Some(id) = id_of(server_id) else {
            return Ok(SudoPasswordState {
                held: false,
                kept: false,
            });
        };

        let kept = self.vault.kept(&id);

        Ok(SudoPasswordState {
            held: kept || self.vault.secret(&id)?.is_some(),
            kept,
        })
    }

    pub fn forget(&mut self, server_id: &str) -> Result<(), StoreError> {
        match id_of(server_id) {
            Some(id) => Ok(self.vault.forget(&id)?),
            None => Ok(()),
        }
    }
}
