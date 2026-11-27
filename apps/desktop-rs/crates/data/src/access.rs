use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::files::{FileModes, JsonObject, VersionedFile, VersionedRead};
use crate::import::SecretId;
use crate::migrations::{ACCESS_BASELINE, ACCESS_MIGRATIONS};
use crate::secrets::account_of;
use crate::servers::is_server_id;
use crate::vault::{StoreError, Vault, remove_record};

const MODES: FileModes = FileModes {
    file: Some(0o600),
    dir: Some(0o700),
};

#[derive(Debug, Clone, Default)]
struct ServerKeys {
    device: Option<String>,
    keys: Vec<(String, String)>,
}

impl ServerKeys {
    fn get(&self, id: &str) -> Option<&String> {
        self.keys
            .iter()
            .find(|(held, _)| held == id)
            .map(|(_, key)| key)
    }
}

fn key_id(server_id: &str, id: &str) -> SecretId {
    SecretId::AccessKey {
        server: server_id.to_owned(),
        key: id.to_owned(),
    }
}

fn listing_file(dir: &Path, server_id: &str) -> Option<VersionedFile> {
    is_server_id(server_id).then(|| {
        VersionedFile::new(
            dir.join(format!("{server_id}.json")),
            ACCESS_MIGRATIONS,
            ACCESS_BASELINE,
        )
        .with_modes(MODES)
    })
}

/// `access/<server>.json` keeps Electron's shape (`device`, `keys` by id); each value names the keychain item holding the key.
pub(crate) fn write_listing<'a>(
    dir: &Path,
    server_id: &str,
    device: Option<&str>,
    ids: impl Iterator<Item = &'a str>,
) -> Result<(), StoreError> {
    let Some(mut file) = listing_file(dir, server_id) else {
        return Err(StoreError::ServerId);
    };

    let keys: JsonObject = ids
        .map(|id| {
            (
                id.to_owned(),
                Value::from(account_of(&key_id(server_id, id))),
            )
        })
        .collect();

    let mut document = JsonObject::new();
    document.insert("device".to_owned(), device.map_or(Value::Null, Value::from));
    document.insert("keys".to_owned(), Value::Object(keys));

    file.write(&document)?;

    Ok(())
}

/// The keys this computer created on a server; the server holds their hashes only.
pub struct AccessVault {
    dir: PathBuf,
    held: HashMap<String, ServerKeys>,
}

impl AccessVault {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            held: HashMap::new(),
        }
    }

    fn file(&self, server_id: &str) -> Option<VersionedFile> {
        listing_file(&self.dir, server_id)
    }

    fn read(&self, vault: &Vault, server_id: &str) -> Result<ServerKeys, StoreError> {
        let mut record = ServerKeys::default();

        let Some(mut file) = self.file(server_id) else {
            return Ok(record);
        };

        let VersionedRead::Read { document, .. } = file.read()? else {
            return Ok(record);
        };

        if let Some(Value::Object(keys)) = document.get("keys") {
            for id in keys.keys() {
                if let Some(key) = vault.secret(&key_id(server_id, id))? {
                    record.keys.push((id.clone(), key));
                }
            }
        }

        record.device = document
            .get("device")
            .and_then(Value::as_str)
            .filter(|device| record.get(device).is_some())
            .map(str::to_owned);

        Ok(record)
    }

    fn load(&mut self, vault: &Vault, server_id: &str) -> Result<&mut ServerKeys, StoreError> {
        if !self.held.contains_key(server_id) {
            let record = self.read(vault, server_id)?;
            self.held.insert(server_id.to_owned(), record);
        }

        Ok(self.held.entry(server_id.to_owned()).or_default())
    }

    /// Without a keychain the keys last until quit, as the connection tokens do: no file names what nothing holds.
    fn save(&self, vault: &Vault, server_id: &str) -> Result<(), StoreError> {
        let Some(record) = self.held.get(server_id) else {
            return Ok(());
        };

        if !vault.sealed() || !is_server_id(server_id) {
            return Ok(());
        }

        write_listing(
            &self.dir,
            server_id,
            record.device.as_deref(),
            record.keys.iter().map(|(id, _)| id.as_str()),
        )
    }

    pub fn key(
        &mut self,
        vault: &Vault,
        server_id: &str,
        id: &str,
    ) -> Result<Option<String>, StoreError> {
        Ok(self.load(vault, server_id)?.get(id).cloned())
    }

    pub fn held(&mut self, vault: &Vault, server_id: &str) -> Result<Vec<String>, StoreError> {
        Ok(self
            .load(vault, server_id)?
            .keys
            .iter()
            .map(|(id, _)| id.clone())
            .collect())
    }

    pub fn device_key(
        &mut self,
        vault: &Vault,
        server_id: &str,
    ) -> Result<Option<String>, StoreError> {
        let record = self.load(vault, server_id)?;

        Ok(record
            .device
            .as_deref()
            .and_then(|device| record.get(device))
            .cloned())
    }

    pub fn keep(
        &mut self,
        vault: &mut Vault,
        server_id: &str,
        id: &str,
        key: &str,
        device: bool,
    ) -> Result<(), StoreError> {
        if !is_server_id(server_id) {
            return Err(StoreError::ServerId);
        }

        vault.keep(&key_id(server_id, id), key)?;

        let record = self.load(vault, server_id)?;
        record.keys.retain(|(held, _)| held != id);
        record.keys.push((id.to_owned(), key.to_owned()));

        if device {
            record.device = Some(id.to_owned());
        }

        self.save(vault, server_id)
    }

    pub fn forget(
        &mut self,
        vault: &mut Vault,
        server_id: &str,
        id: &str,
    ) -> Result<(), StoreError> {
        vault.forget(&key_id(server_id, id))?;

        let record = self.load(vault, server_id)?;
        record.keys.retain(|(held, _)| held != id);

        if record.device.as_deref() == Some(id) {
            record.device = None;
        }

        self.save(vault, server_id)
    }

    /// Drops what the server no longer lists: a key revoked from another computer.
    pub fn keep_only(
        &mut self,
        vault: &mut Vault,
        server_id: &str,
        listed: &[String],
    ) -> Result<(), StoreError> {
        let gone: Vec<String> = self
            .load(vault, server_id)?
            .keys
            .iter()
            .map(|(id, _)| id.clone())
            .filter(|id| !listed.contains(id))
            .collect();

        if gone.is_empty() {
            return Ok(());
        }

        for id in &gone {
            vault.forget(&key_id(server_id, id))?;
        }

        let record = self.load(vault, server_id)?;
        record.keys.retain(|(id, _)| !gone.contains(id));

        if record
            .device
            .as_ref()
            .is_some_and(|device| gone.contains(device))
        {
            record.device = None;
        }

        self.save(vault, server_id)
    }

    pub fn clear(&mut self, vault: &mut Vault, server_id: &str) -> Result<(), StoreError> {
        let ids = self.held(vault, server_id)?;

        for id in &ids {
            vault.forget(&key_id(server_id, id))?;
        }

        self.held.remove(server_id);

        if let Some(file) = self.file(server_id) {
            remove_record(file.path())?;
        }

        Ok(())
    }
}
