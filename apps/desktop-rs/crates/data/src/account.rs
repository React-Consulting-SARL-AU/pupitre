use std::fs;
use std::io;
use std::path::PathBuf;

use serde_json::Value;

use crate::files::{
    FileModes, JsonObject, REVISION_KEY, VersionedFile, VersionedRead, forget_copies,
};
use crate::migrations::{ACCOUNT_BASELINE, ACCOUNT_MIGRATIONS};

const MODES: FileModes = FileModes {
    file: Some(0o600),
    dir: Some(0o700),
};

/// `identity` and `device` keep the platform's shape as written; the token lives in the keychain, never here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AccountRecord {
    pub identity: Option<JsonObject>,
    pub device: Option<JsonObject>,
    pub checked_at: Option<String>,
    /// Top-level keys this version does not name, written back as they came.
    pub other: JsonObject,
}

const NAMED: [&str; 4] = ["checkedAt", "device", "identity", REVISION_KEY];

impl AccountRecord {
    fn from_document(document: &JsonObject) -> Self {
        Self {
            identity: document.get("identity").and_then(Value::as_object).cloned(),
            device: document.get("device").and_then(Value::as_object).cloned(),
            checked_at: document
                .get("checkedAt")
                .and_then(Value::as_str)
                .map(str::to_owned),
            other: document
                .iter()
                .filter(|(key, _)| !NAMED.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        }
    }

    fn to_document(&self) -> JsonObject {
        let object = |held: &Option<JsonObject>| held.clone().map_or(Value::Null, Value::Object);

        let mut out = JsonObject::new();
        out.insert(
            "checkedAt".to_owned(),
            self.checked_at.clone().map_or(Value::Null, Value::from),
        );
        out.insert("device".to_owned(), object(&self.device));
        out.insert("identity".to_owned(), object(&self.identity));
        out.extend(self.other.clone());

        out
    }
}

pub struct AccountStore {
    path: PathBuf,
    file: VersionedFile,
    /// A newer version's file refuses this write: held for the run rather than written over it.
    unsaved: Option<AccountRecord>,
}

impl AccountStore {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();

        Self {
            file: Self::file(&path),
            path,
            unsaved: None,
        }
    }

    fn file(path: &PathBuf) -> VersionedFile {
        VersionedFile::new(path, ACCOUNT_MIGRATIONS, ACCOUNT_BASELINE).with_modes(MODES)
    }

    /// Migrated records are written back once: filling defaults in memory would shift them when a default changes.
    pub fn record(&mut self) -> io::Result<AccountRecord> {
        if let Some(unsaved) = &self.unsaved {
            return Ok(unsaved.clone());
        }

        let VersionedRead::Read {
            document, migrated, ..
        } = self.file.read()?
        else {
            return Ok(AccountRecord::default());
        };

        let kept = AccountRecord::from_document(&document);

        if migrated {
            self.file.write(&kept.to_document())?;
        }

        Ok(kept)
    }

    pub fn remember(&mut self, record: AccountRecord) -> io::Result<()> {
        if !self.file.write(&record.to_document())? {
            self.unsaved = Some(record);
        }

        Ok(())
    }

    /// A sign-out leaves no copy behind: an older record would keep what the reader asked to erase.
    pub fn clear(&mut self) -> io::Result<()> {
        self.unsaved = None;

        for path in [self.path.clone(), self.file.corrupt_path()] {
            match fs::remove_file(path) {
                Err(failure) if failure.kind() != io::ErrorKind::NotFound => return Err(failure),
                _ => {}
            }
        }

        forget_copies(&self.path)?;
        self.file = Self::file(&self.path);

        Ok(())
    }
}
