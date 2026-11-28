use pupitre_data::secrets::{MemorySecretStore, SecretError, SecretStore};
use pupitre_data::vault::Vault;

pub struct NoKeychain;

impl SecretStore for NoKeychain {
    fn get(&self, _account: &str) -> Result<Option<String>, SecretError> {
        Err(SecretError::Unavailable)
    }

    fn set(&mut self, _account: &str, _value: &str) -> Result<(), SecretError> {
        Err(SecretError::Unavailable)
    }

    fn delete(&mut self, _account: &str) -> Result<(), SecretError> {
        Err(SecretError::Unavailable)
    }
}

pub fn sealed_vault() -> Vault {
    Vault::new(Box::new(MemorySecretStore::default()))
}

pub fn open_vault() -> Vault {
    Vault::new(Box::new(NoKeychain))
}
