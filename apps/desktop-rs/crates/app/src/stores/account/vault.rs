use std::sync::{Mutex, PoisonError};

use data::account::{AccountRecord, AccountStore};
use data::files::JsonObject;
use data::import::SecretId;
use platform::{AccountVault, AccountView};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::runtime::secrets::Secrets;

/// Where the account record lives: the own folder's file, or memory for a run that writes nothing.
enum Record {
    File(AccountStore),
    Memory(AccountRecord),
}

/// The token in the keychain, the identity and device in `account.json`, as Electron kept them.
pub struct AppVault {
    secrets: Secrets,
    record: Mutex<Record>,
}

fn object_of(value: &impl Serialize) -> Option<JsonObject> {
    match serde_json::to_value(value) {
        Ok(Value::Object(object)) => Some(object),
        _ => None,
    }
}

fn read_of<T: DeserializeOwned>(object: Option<&JsonObject>) -> Option<T> {
    serde_json::from_value(Value::Object(object?.clone())).ok()
}

impl AppVault {
    pub fn new(secrets: Secrets, store: Option<AccountStore>) -> Self {
        let record = match store {
            Some(store) => Record::File(store),
            None => Record::Memory(AccountRecord::default()),
        };

        Self {
            secrets,
            record: Mutex::new(record),
        }
    }

    fn with<T>(&self, use_record: impl FnOnce(&mut Record) -> T) -> T {
        use_record(&mut self.record.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl AccountVault for AppVault {
    fn token(&self) -> Option<String> {
        self.secrets
            .vault()
            .secret(&SecretId::AccountToken)
            .unwrap_or_else(|error| {
                log::warn!("account token: {error}");
                None
            })
    }

    fn keep(&self, token: &str) {
        if let Err(error) = self.secrets.vault().keep(&SecretId::AccountToken, token) {
            log::warn!("account token: {error}");
        }
    }

    fn view(&self) -> AccountView {
        let record = self.with(|record| match record {
            Record::File(store) => store.record().unwrap_or_else(|error| {
                log::warn!("account.json: {error}");
                AccountRecord::default()
            }),
            Record::Memory(held) => held.clone(),
        });

        AccountView {
            identity: read_of(record.identity.as_ref()),
            device: read_of(record.device.as_ref()),
            checked_at: record.checked_at,
        }
    }

    /// Keys this version does not name stay as they came.
    fn remember(&self, view: AccountView) {
        self.with(|record| {
            let other = match record {
                Record::File(store) => store.record().map(|held| held.other).unwrap_or_default(),
                Record::Memory(held) => held.other.clone(),
            };
            let next = AccountRecord {
                identity: view.identity.as_ref().and_then(object_of),
                device: view.device.as_ref().and_then(object_of),
                checked_at: view.checked_at,
                other,
            };

            match record {
                Record::File(store) => {
                    if let Err(error) = store.remember(next) {
                        log::warn!("account.json: {error}");
                    }
                }
                Record::Memory(held) => *held = next,
            }
        });
    }

    fn clear(&self) {
        if let Err(error) = self.secrets.vault().forget(&SecretId::AccountToken) {
            log::warn!("account token: {error}");
        }

        self.with(|record| match record {
            Record::File(store) => {
                if let Err(error) = store.clear() {
                    log::warn!("account.json: {error}");
                }
            }
            Record::Memory(held) => *held = AccountRecord::default(),
        });
    }

    fn sealed(&self) -> bool {
        self.secrets.vault().sealed()
    }
}

#[cfg(test)]
mod tests {
    use platform::AccountDevice;

    use super::*;

    #[test]
    fn a_run_that_writes_nothing_keeps_the_device_in_memory_and_clears_it() {
        let vault = AppVault::new(Secrets::for_tests(), None);
        let device = AccountDevice {
            id: "d1".into(),
            name: "laptop".into(),
            fingerprint: "SHA256:x".into(),
            public_key: "ssh-ed25519 AAAA".into(),
        };

        vault.keep("token");
        vault.remember(AccountView {
            device: Some(device.clone()),
            ..AccountView::default()
        });

        assert_eq!(vault.token().as_deref(), Some("token"));
        assert_eq!(vault.view().device, Some(device));

        vault.clear();

        assert_eq!(vault.token(), None);
        assert_eq!(vault.view(), AccountView::default());
    }

    #[test]
    fn the_own_folder_writes_account_json_without_the_token() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let path = folder.path().join("account.json");
        let vault = AppVault::new(Secrets::for_tests(), Some(AccountStore::open(&path)));

        vault.keep("secret-token");
        vault.remember(AccountView {
            checked_at: Some("2026-11-27T10:00:00Z".into()),
            ..AccountView::default()
        });

        let written = std::fs::read_to_string(&path).unwrap_or_default();

        assert!(written.contains("2026-11-27T10:00:00Z"));
        assert!(!written.contains("secret-token"));
    }
}
