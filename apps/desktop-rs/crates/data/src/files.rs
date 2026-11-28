use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

pub type JsonObject = Map<String, Value>;

pub const REVISION_KEY: &str = "version";

pub struct StoreMigration {
    pub id: u64,
    pub slug: &'static str,
    pub apply: fn(JsonObject) -> JsonObject,
}

#[derive(Debug, PartialEq)]
pub struct Migrated {
    pub document: JsonObject,
    pub revision: u64,
    pub applied: Vec<u64>,
}

pub fn expected_revision(migrations: &[StoreMigration]) -> u64 {
    migrations.iter().map(|one| one.id).max().unwrap_or(0)
}

pub fn revision_of(document: &JsonObject) -> u64 {
    document
        .get(REVISION_KEY)
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

/// A file from a newer version is returned untouched: today's migrations cannot repair tomorrow's shape.
pub fn migrate(document: JsonObject, migrations: &[StoreMigration]) -> Migrated {
    let from = revision_of(&document);
    let expected = expected_revision(migrations);

    if from >= expected {
        return Migrated {
            document,
            revision: from,
            applied: Vec::new(),
        };
    }

    let mut ordered: Vec<&StoreMigration> = migrations.iter().filter(|one| one.id > from).collect();
    ordered.sort_by_key(|one| one.id);

    let mut carried = document;
    let mut applied = Vec::new();

    for migration in ordered {
        carried = (migration.apply)(carried);
        applied.push(migration.id);
    }

    carried.insert(REVISION_KEY.to_owned(), Value::from(expected));

    Migrated {
        document: carried,
        revision: expected,
        applied,
    }
}

#[derive(Clone, Copy, Default)]
pub struct FileModes {
    pub file: Option<u32>,
    pub dir: Option<u32>,
}

pub fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(failure) => Err(failure),
    }
}

/// Written aside and renamed over: a crash leaves the previous file or the new one, never a truncated one.
pub fn write_atomically(path: &Path, text: impl AsRef<[u8]>, modes: FileModes) -> io::Result<()> {
    let staging = suffixed(path, ".tmp");

    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;

        if let Some(mode) = modes.dir {
            set_mode(dir, mode)?;
        }
    }

    fs::write(&staging, text)?;

    if let Some(mode) = modes.file {
        set_mode(&staging, mode)?;
    }

    fs::rename(&staging, path)
}

#[cfg(unix)]
pub fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
pub fn set_mode(_path: &Path, _mode: u32) -> io::Result<()> {
    Ok(())
}

pub fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);

    PathBuf::from(name)
}

/// Never overwritten: a batch replayed on a repaired file must not erase what a rollback would go back to.
pub fn keep_copy(path: &Path, revision: u64, modes: FileModes) -> io::Result<Option<PathBuf>> {
    let copy = suffixed(path, &format!(".r{revision}"));

    if read_optional(&copy)?.is_some() {
        return Ok(Some(copy));
    }

    let Some(text) = read_optional(path)? else {
        return Ok(None);
    };

    write_atomically(&copy, &text, modes)?;

    Ok(Some(copy))
}

#[derive(Debug, PartialEq)]
pub enum VersionedRead {
    Absent,
    Corrupt {
        copy: PathBuf,
    },
    Read {
        document: JsonObject,
        revision: u64,
        migrated: bool,
    },
}

pub struct VersionedFile {
    path: PathBuf,
    version: u64,
    migrations: &'static [StoreMigration],
    valid: Option<fn(&JsonObject) -> bool>,
    modes: FileModes,
    loaded: bool,
    frozen: bool,
}

impl VersionedFile {
    pub fn new(
        path: impl Into<PathBuf>,
        migrations: &'static [StoreMigration],
        baseline: u64,
    ) -> Self {
        Self {
            path: path.into(),
            version: baseline.max(expected_revision(migrations)),
            migrations,
            valid: None,
            modes: FileModes::default(),
            loaded: false,
            frozen: false,
        }
    }

    pub fn with_valid(mut self, valid: fn(&JsonObject) -> bool) -> Self {
        self.valid = Some(valid);
        self
    }

    pub fn with_modes(mut self, modes: FileModes) -> Self {
        self.modes = modes;
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Written by a newer version of the app: read, never written, so a rollback finds it whole.
    pub fn frozen(&self) -> bool {
        self.frozen
    }

    pub fn corrupt_path(&self) -> PathBuf {
        suffixed(&self.path, ".corrupt")
    }

    pub fn read(&mut self) -> io::Result<VersionedRead> {
        self.loaded = true;
        self.frozen = false;

        let Some(text) = read_optional(&self.path)? else {
            return Ok(VersionedRead::Absent);
        };

        let document = match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(document)) if self.valid.is_none_or(|valid| valid(&document)) => {
                document
            }
            _ => return self.corrupt(&text),
        };

        let from = revision_of(&document);
        let migrated = migrate(document, self.migrations);

        self.frozen = migrated.revision > self.version;

        if !migrated.applied.is_empty() {
            keep_copy(&self.path, from, self.modes)?;
        }

        Ok(VersionedRead::Read {
            migrated: !migrated.applied.is_empty(),
            document: migrated.document,
            revision: migrated.revision,
        })
    }

    pub fn write(&mut self, document: &JsonObject) -> io::Result<bool> {
        if !self.loaded {
            self.read()?;
        }

        if self.frozen {
            return Ok(false);
        }

        let mut stamped = JsonObject::new();
        stamped.insert(REVISION_KEY.to_owned(), Value::from(self.version));

        for (key, value) in document {
            if key != REVISION_KEY {
                stamped.insert(key.clone(), value.clone());
            }
        }

        write_atomically(&self.path, render(&Value::Object(stamped)), self.modes)?;

        Ok(true)
    }

    fn corrupt(&self, text: &str) -> io::Result<VersionedRead> {
        let copy = self.corrupt_path();
        write_atomically(&copy, text, self.modes)?;

        Ok(VersionedRead::Corrupt { copy })
    }
}

/// Same bytes as `JSON.stringify(value, null, 2)` plus a final newline, for the shapes the stores hold.
pub fn render(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap_or_default();
    text.push('\n');

    text
}

/// A sign-out that left an older copy of the account record behind would keep what the reader asked to erase.
pub fn forget_copies(path: &Path) -> io::Result<()> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(());
    };

    let prefix = format!("{}.r", name.to_string_lossy());

    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(failure) => return Err(failure),
    };

    for entry in entries {
        let entry = entry?;

        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            fs::remove_file(entry.path())?;
        }
    }

    Ok(())
}
