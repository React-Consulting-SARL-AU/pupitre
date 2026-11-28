use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::Value;

use crate::access::write_listing;
use crate::files::{FileModes, render, write_atomically};
use crate::local_storage::{LocalStorage, read_local_storage};
use crate::safe_storage::ElectronUnsealer;

/// The packaged Electron app never renamed itself: its folder and its keychain item carry the package's name.
pub const PRODUCTION_NAME: &str = "@pupitre/desktop";
pub const DEVELOPMENT_NAME: &str = "Pupitre Dev";

const SERVERS: &str = "servers.json";
const SECRET_MODE: u32 = 0o600;
const DIR_MODE: u32 = 0o700;
const KNOWN_HOSTS: &str = "ssh/known_hosts";
const LOCAL_STORAGE: &str = "Local Storage/leveldb";

#[derive(Debug, Clone, PartialEq)]
pub struct ElectronFolder {
    pub path: PathBuf,
    /// The name `safeStorage` keyed its keychain item with: the dev builds rename the app before any secret is sealed.
    pub app_name: &'static str,
}

/// Production first, then every dev variant (`Pupitre Dev`, `Pupitre Dev (<platform host>)`).
pub fn electron_folders(app_data: &Path) -> io::Result<Vec<ElectronFolder>> {
    let mut found = Vec::new();
    let production = app_data.join(PRODUCTION_NAME);

    if production.is_dir() {
        found.push(ElectronFolder {
            path: production,
            app_name: PRODUCTION_NAME,
        });
    }

    let mut development: Vec<PathBuf> = match fs::read_dir(app_data) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .filter(|entry| is_development_name(&entry.file_name().to_string_lossy()))
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect(),
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(failure) => return Err(failure),
    };
    development.sort();

    found.extend(development.into_iter().map(|path| ElectronFolder {
        path,
        app_name: DEVELOPMENT_NAME,
    }));

    Ok(found)
}

fn is_development_name(name: &str) -> bool {
    name == DEVELOPMENT_NAME
        || (name.starts_with(&format!("{DEVELOPMENT_NAME} (")) && name.ends_with(')'))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SecretId {
    AccountToken,
    ConnectionToken(String),
    SudoPassword(String),
    AccessKey { server: String, key: String },
}

/// Where unsealed secrets go: the new app's own keychain sealer, or a fake in tests.
pub trait SecretSink {
    fn has(&self, id: &SecretId) -> bool;
    fn put(&mut self, id: SecretId, value: String) -> Result<(), String>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Taken,
    Skipped(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportItem {
    pub name: String,
    pub outcome: Outcome,
}

#[derive(Debug, Default, PartialEq)]
pub struct ImportReport {
    pub items: Vec<ImportItem>,
}

impl ImportReport {
    pub fn outcome(&self, name: &str) -> Option<&Outcome> {
        self.items
            .iter()
            .find(|item| item.name == name)
            .map(|item| &item.outcome)
    }

    fn note(&mut self, name: impl Into<String>, outcome: Outcome) {
        self.items.push(ImportItem {
            name: name.into(),
            outcome,
        });
    }
}

pub struct Importer<'a> {
    pub source: &'a ElectronFolder,
    pub destination: &'a Path,
    /// Built by the caller for this system and for `source.app_name`.
    pub unsealer: &'a ElectronUnsealer<'a>,
}

impl Importer<'_> {
    /// The renderer's settings stay as raw `localStorage` strings: each screen of the new app maps its own keys.
    pub fn local_storage(&self) -> io::Result<LocalStorage> {
        read_local_storage(&self.source.path.join(LOCAL_STORAGE))
    }

    /// Reads the Electron folder only; anything already in the destination is kept, so a second run takes nothing.
    pub fn run(&self, secrets: &mut dyn SecretSink) -> ImportReport {
        let found = inventory(&self.source.path);
        let mut report = ImportReport::default();

        for name in &found.stores {
            self.copy_file(name, FileModes::default(), &mut report);
        }

        if report.outcome(SERVERS) == Some(&Outcome::Taken) {
            self.point_keys_at_destination(&mut report);
        }

        let private = FileModes {
            file: Some(SECRET_MODE),
            dir: Some(DIR_MODE),
        };

        for name in &found.keys {
            self.copy_file(name, private, &mut report);
        }

        if found.known_hosts {
            self.copy_file(KNOWN_HOSTS, FileModes::default(), &mut report);
        }

        for (relative, id) in found.sealed {
            let sealed =
                fs::read(self.source.path.join(&relative)).map_err(|failure| failure.to_string());
            self.take_secret(secrets, &mut report, relative, id, sealed);
        }

        for server in &found.access {
            self.take_access(secrets, &mut report, server);
        }

        report
    }

    /// `keyPath` names the key inside the Electron folder; the copy must name the one this import laid down.
    fn point_keys_at_destination(&self, report: &mut ImportReport) {
        let path = self.destination.join(SERVERS);
        let from = self.source.path.join("keys");
        let to = self.destination.join("keys");

        let Ok(Ok(Value::Object(mut document))) =
            fs::read_to_string(&path).map(|text| serde_json::from_str::<Value>(&text))
        else {
            return;
        };

        let Some(Value::Array(servers)) = document.get_mut("servers") else {
            return;
        };

        for server in servers.iter_mut().filter_map(Value::as_object_mut) {
            let moved = server
                .get("keyPath")
                .and_then(Value::as_str)
                .and_then(|held| Path::new(held).strip_prefix(&from).ok())
                .map(|inside| to.join(inside).to_string_lossy().into_owned());

            if let Some(moved) = moved {
                server.insert("keyPath".to_owned(), Value::String(moved));
            }
        }

        if let Err(failure) = write_atomically(
            &path,
            render(&Value::Object(document)),
            FileModes::default(),
        ) {
            report.note(
                format!("{SERVERS}#keyPath"),
                Outcome::Failed(failure.to_string()),
            );
        }
    }

    fn copy_file(&self, relative: &str, modes: FileModes, report: &mut ImportReport) {
        let from = self.source.path.join(relative);
        let to = self.destination.join(relative);

        if to.exists() {
            report.note(
                relative,
                Outcome::Skipped("already in the new folder".to_owned()),
            );
            return;
        }

        let outcome = match fs::read(&from) {
            Ok(bytes) => match write_atomically(&to, bytes, modes) {
                Ok(()) => Outcome::Taken,
                Err(failure) => Outcome::Failed(failure.to_string()),
            },
            Err(failure) if failure.kind() == io::ErrorKind::NotFound => {
                Outcome::Skipped("absent in the Electron folder".to_owned())
            }
            Err(failure) => Outcome::Failed(failure.to_string()),
        };

        report.note(relative, outcome);
    }

    /// True when the secret is in the new keychain, taken now or by an earlier run.
    fn take_secret(
        &self,
        secrets: &mut dyn SecretSink,
        report: &mut ImportReport,
        relative: String,
        id: SecretId,
        sealed: Result<Vec<u8>, String>,
    ) -> bool {
        if secrets.has(&id) {
            report.note(
                relative,
                Outcome::Skipped("already in the new keychain".to_owned()),
            );
            return true;
        }

        let value = sealed.and_then(|bytes| {
            self.unsealer
                .unseal(&bytes)
                .map_err(|failure| failure.to_string())
        });

        let outcome = match value.map(|value| secrets.put(id, value)) {
            Ok(Ok(())) => Outcome::Taken,
            Ok(Err(failure)) | Err(failure) => Outcome::Failed(failure),
        };
        let held = outcome == Outcome::Taken;

        report.note(relative, outcome);

        held
    }

    /// Each key Electron sealed inside the record moves to the keychain; the listing is written in Electron's shape.
    fn take_access(&self, secrets: &mut dyn SecretSink, report: &mut ImportReport, server: &str) {
        let relative = format!("access/{server}.json");
        let path = self.source.path.join(&relative);

        let record =
            match fs::read_to_string(&path).map(|text| serde_json::from_str::<Value>(&text)) {
                Ok(Ok(Value::Object(record))) => record,
                Ok(_) => {
                    report.note(relative, Outcome::Failed("not a JSON object".to_owned()));
                    return;
                }
                Err(failure) => {
                    report.note(relative, Outcome::Failed(failure.to_string()));
                    return;
                }
            };

        let mut held: Vec<String> = Vec::new();

        if let Some(Value::Object(keys)) = record.get("keys") {
            for (key, sealed) in keys {
                let sealed = match sealed.as_str().map(|text| BASE64.decode(text)) {
                    Some(Ok(bytes)) => Ok(bytes),
                    _ => Err("not a base64 sealed value".to_owned()),
                };
                let id = SecretId::AccessKey {
                    server: server.to_owned(),
                    key: key.clone(),
                };

                if self.take_secret(secrets, report, format!("{relative}#{key}"), id, sealed) {
                    held.push(key.clone());
                }
            }
        }

        let device = record
            .get("device")
            .and_then(Value::as_str)
            .filter(|device| held.iter().any(|key| key == device));

        let outcome = if self.destination.join(&relative).exists() {
            Outcome::Skipped("already in the new folder".to_owned())
        } else if held.is_empty() {
            Outcome::Skipped("no key could be taken".to_owned())
        } else {
            match write_listing(
                &self.destination.join("access"),
                server,
                device,
                held.iter().map(String::as_str),
            ) {
                Ok(()) => Outcome::Taken,
                Err(failure) => Outcome::Failed(failure.to_string()),
            }
        };

        report.note(relative, outcome);
    }
}

/// The files of a folder, sorted, without the `.tmp` a crashed write leaves behind.
fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.path().is_file())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| !name.ends_with(".tmp"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();

    names
}

/// What an Electron folder holds that the import takes, listed without reading any value.
#[derive(Debug, Default, PartialEq)]
pub struct Inventory {
    /// Root `*.json` stores, the connection records among them.
    pub stores: Vec<String>,
    /// `keys/<file>`, private and public halves.
    pub keys: Vec<String>,
    pub known_hosts: bool,
    /// Sealed files: account and connection tokens, sudo passwords.
    pub sealed: Vec<(String, SecretId)>,
    /// Servers with an `access/<server>.json` whose keys are sealed inside.
    pub access: Vec<String>,
    pub local_storage: bool,
}

pub fn inventory(source: &Path) -> Inventory {
    let root = files_in(source);

    let tokens = root.iter().filter_map(|name| {
        let kind = name.strip_suffix(".token")?;
        let id = if kind == "account" {
            SecretId::AccountToken
        } else {
            SecretId::ConnectionToken(kind.to_owned())
        };

        Some((name.clone(), id))
    });

    let passwords = files_in(&source.join("sudo"))
        .into_iter()
        .filter_map(|name| {
            let server = name.strip_suffix(".password")?.to_owned();

            Some((format!("sudo/{name}"), SecretId::SudoPassword(server)))
        });

    Inventory {
        stores: root
            .iter()
            .filter(|name| name.ends_with(".json"))
            .cloned()
            .collect(),
        keys: files_in(&source.join("keys"))
            .into_iter()
            .map(|name| format!("keys/{name}"))
            .collect(),
        known_hosts: source.join(KNOWN_HOSTS).is_file(),
        sealed: tokens.chain(passwords).collect(),
        access: files_in(&source.join("access"))
            .into_iter()
            .filter_map(|name| name.strip_suffix(".json").map(str::to_owned))
            .collect(),
        local_storage: source.join(LOCAL_STORAGE).is_dir(),
    }
}
