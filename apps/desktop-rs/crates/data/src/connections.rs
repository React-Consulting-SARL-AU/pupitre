use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::files::{FileModes, JsonObject, VersionedFile, VersionedRead};
use crate::import::SecretId;
use crate::migrations::{CONNECTIONS_BASELINE, CONNECTIONS_MIGRATIONS};
use crate::vault::{StoreError, Vault, remove_record};

const MODES: FileModes = FileModes {
    file: Some(0o600),
    dir: Some(0o700),
};

/// Mirrors `CONNECTION_KINDS` in `packages/shared/src/catalog`; a kind outside it names no file.
pub const CONNECTION_KINDS: [&str; 10] = [
    "cloudflare",
    "wrangler",
    "github",
    "1password",
    "infisical",
    "neon",
    "vercel",
    "supabase",
    "stripe",
    "backup",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionAccount {
    pub id: String,
    pub name: String,
}

impl ConnectionAccount {
    fn read(value: &Value) -> Option<Self> {
        let id = value.get("id")?.as_str().filter(|id| !id.is_empty())?;
        let name = value
            .get("name")?
            .as_str()
            .filter(|name| !name.is_empty())?;

        Some(Self {
            id: id.to_owned(),
            name: name.to_owned(),
        })
    }
}

/// `<kind>.json` beside each token: the account it answers for and non-secret settings; the token is in the keychain.
pub struct Connections {
    dir: PathBuf,
}

impl Connections {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn record_path(&self, kind: &str) -> Result<PathBuf, StoreError> {
        if !CONNECTION_KINDS.contains(&kind) {
            return Err(StoreError::ConnectionKind);
        }

        Ok(self.dir.join(format!("{kind}.json")))
    }

    fn file(path: &Path) -> VersionedFile {
        VersionedFile::new(path, CONNECTIONS_MIGRATIONS, CONNECTIONS_BASELINE).with_modes(MODES)
    }

    fn record(&self, kind: &str) -> Result<Option<JsonObject>, StoreError> {
        let mut file = Self::file(&self.record_path(kind)?);

        let VersionedRead::Read {
            document, migrated, ..
        } = file.read()?
        else {
            return Ok(None);
        };

        if migrated {
            file.write(&document)?;
        }

        Ok(Some(document))
    }

    pub fn token(&self, vault: &Vault, kind: &str) -> Result<Option<String>, StoreError> {
        self.record_path(kind)?;

        Ok(vault.secret(&SecretId::ConnectionToken(kind.to_owned()))?)
    }

    pub fn account(&self, kind: &str) -> Result<Option<ConnectionAccount>, StoreError> {
        Ok(self
            .record(kind)?
            .and_then(|record| record.get("connection").and_then(ConnectionAccount::read)))
    }

    /// Non-secret values kept beside the token: a bucket's address, a public key.
    pub fn settings(&self, kind: &str) -> Result<Option<JsonObject>, StoreError> {
        Ok(self
            .record(kind)?
            .and_then(|record| record.get("settings").and_then(Value::as_object).cloned()))
    }

    /// The record, not the keychain, says a token was given: a refusing keychain keeps it for the run only.
    pub fn holds(&self, kind: &str) -> bool {
        self.record_path(kind).is_ok_and(|path| path.exists())
    }

    pub fn connect(
        &self,
        vault: &mut Vault,
        kind: &str,
        token: &str,
        account: Option<&ConnectionAccount>,
        settings: Option<JsonObject>,
    ) -> Result<(), StoreError> {
        let path = self.record_path(kind)?;

        vault.keep(&SecretId::ConnectionToken(kind.to_owned()), token)?;

        let named = account.map_or(Value::Null, |account| {
            let mut out = JsonObject::new();
            out.insert("id".to_owned(), Value::from(account.id.clone()));
            out.insert("name".to_owned(), Value::from(account.name.clone()));

            Value::Object(out)
        });

        let mut document = JsonObject::new();
        document.insert("connection".to_owned(), named);

        if let Some(settings) = settings {
            document.insert("settings".to_owned(), Value::Object(settings));
        }

        Self::file(&path).write(&document)?;

        Ok(())
    }

    pub fn clear(&self, vault: &mut Vault, kind: &str) -> Result<(), StoreError> {
        let path = self.record_path(kind)?;

        vault.forget(&SecretId::ConnectionToken(kind.to_owned()))?;
        remove_record(&path)?;

        Ok(())
    }
}
