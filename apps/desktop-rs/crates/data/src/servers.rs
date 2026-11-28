use std::collections::HashSet;
use std::io;
use std::path::PathBuf;

use serde_json::Value;

use crate::files::{JsonObject, VersionedFile, VersionedRead};
use crate::migrations::{SERVERS_BASELINE, SERVERS_MIGRATIONS};
use crate::ssh_config::{Origin, SshServer, is_ssh_host, is_ssh_user, ssh_slug};

const DEFAULT_PORT: u32 = 22;
const NAME_LIMIT: usize = 60;
const HOST_LIMIT: usize = 120;
const SERVER_ID_MAX: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u32,
    pub user: String,
    pub origin: Origin,
    pub slug: Option<String>,
    pub key_path: Option<String>,
    pub host_fingerprint: Option<String>,
    /// Kept as written: the platform owns its shape.
    pub grant: Option<JsonObject>,
}

impl Server {
    pub fn ssh(&self) -> SshServer {
        SshServer {
            id: self.id.clone(),
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
            origin: self.origin,
            slug: self.slug.clone(),
            key_path: self.key_path.as_ref().map(PathBuf::from),
            host_fingerprint: self.host_fingerprint.clone(),
        }
    }

    fn to_value(&self) -> Value {
        let mut out = JsonObject::new();

        if let Some(grant) = &self.grant {
            out.insert("grant".to_owned(), Value::Object(grant.clone()));
        }

        out.insert("host".to_owned(), Value::from(self.host.clone()));

        if let Some(pin) = &self.host_fingerprint {
            out.insert("hostFingerprint".to_owned(), Value::from(pin.clone()));
        }

        out.insert("id".to_owned(), Value::from(self.id.clone()));

        if let Some(key) = &self.key_path {
            out.insert("keyPath".to_owned(), Value::from(key.clone()));
        }

        out.insert("name".to_owned(), Value::from(self.name.clone()));
        out.insert(
            "origin".to_owned(),
            Value::from(match self.origin {
                Origin::App => "app",
                Origin::System => "system",
            }),
        );
        out.insert("port".to_owned(), Value::from(self.port));

        if let Some(slug) = &self.slug {
            out.insert("slug".to_owned(), Value::from(slug.clone()));
        }

        out.insert("user".to_owned(), Value::from(self.user.clone()));

        Value::Object(out)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServersConfig {
    pub active: Option<String>,
    pub dismissed: Vec<String>,
    pub servers: Vec<Server>,
}

impl ServersConfig {
    pub fn to_document(&self) -> JsonObject {
        let mut out = JsonObject::new();

        out.insert(
            "active".to_owned(),
            self.active.clone().map_or(Value::Null, Value::from),
        );
        out.insert("dismissed".to_owned(), Value::from(self.dismissed.clone()));
        out.insert(
            "servers".to_owned(),
            Value::Array(self.servers.iter().map(Server::to_value).collect()),
        );

        out
    }
}

pub fn is_server_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= SERVER_ID_MAX
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn text<'a>(raw: &'a JsonObject, key: &str) -> Option<&'a str> {
    raw.get(key)
        .and_then(Value::as_str)
        .filter(|held| !held.is_empty())
}

fn cut(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

fn normalise_server(raw: &JsonObject) -> Option<Server> {
    let (id, name, host) = (text(raw, "id")?, text(raw, "name")?, text(raw, "host")?);

    // Before version 3 an entry pointed at a block of the system SSH config, so no origin reads as "system".
    let origin = if raw.get("origin").and_then(Value::as_str) == Some("app") {
        Origin::App
    } else {
        Origin::System
    };

    let port = raw
        .get("port")
        .and_then(Value::as_u64)
        .filter(|port| *port > 0)
        .and_then(|port| u32::try_from(port).ok())
        .unwrap_or(DEFAULT_PORT);

    let grant = raw
        .get("grant")
        .and_then(Value::as_object)
        .filter(|grant| {
            grant
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| !id.is_empty())
        })
        .cloned();

    Some(Server {
        id: id.to_owned(),
        name: cut(name, NAME_LIMIT),
        host: cut(host, HOST_LIMIT),
        port,
        user: raw
            .get("user")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        slug: text(raw, "slug")
            .filter(|_| origin == Origin::App)
            .and_then(ssh_slug),
        key_path: text(raw, "keyPath")
            .filter(|_| origin == Origin::App)
            .map(str::to_owned),
        host_fingerprint: text(raw, "hostFingerprint").map(str::to_owned),
        origin,
        grant,
    })
}

/// An entry written before these checks, or by hand, must never reach the SSH configuration.
fn fit_for_ssh(server: &Server) -> bool {
    let account =
        (server.origin == Origin::System && server.user.is_empty()) || is_ssh_user(&server.user);

    is_server_id(&server.id) && is_ssh_host(&server.host) && account
}

pub fn normalise(raw: &JsonObject) -> ServersConfig {
    let servers: Vec<Server> = raw
        .get("servers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter_map(normalise_server)
        .filter(fit_for_ssh)
        .collect();

    let wanted = raw.get("active").and_then(Value::as_str);
    let active = match wanted {
        Some(id) if servers.iter().any(|server| server.id == id) => Some(id.to_owned()),
        _ => servers.first().map(|server| server.id.clone()),
    };

    let mut seen = HashSet::new();
    let dismissed = raw
        .get("dismissed")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|id| !id.is_empty() && seen.insert(*id))
        .map(str::to_owned)
        .collect();

    ServersConfig {
        active,
        dismissed,
        servers,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ServersError {
    #[error("servers.json unreadable, copy kept at {0}")]
    Unreadable(PathBuf),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// A file that exists but cannot be read is not an empty list: nothing is written over it until re-read.
pub struct ServersStore {
    file: VersionedFile,
    unreadable: bool,
    current: ServersConfig,
}

impl ServersStore {
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        let file = VersionedFile::new(path, SERVERS_MIGRATIONS, SERVERS_BASELINE)
            .with_valid(|document| document.get("servers").is_some_and(Value::is_array));

        let mut store = Self {
            file,
            unreadable: false,
            current: ServersConfig::default(),
        };
        store.reload()?;

        Ok(store)
    }

    /// Migrated files are written back once: completed only in memory, an old file would follow any later change of defaults.
    pub fn reload(&mut self) -> io::Result<&ServersConfig> {
        let held = self.file.read()?;

        self.unreadable = matches!(held, VersionedRead::Corrupt { .. });
        self.current = match held {
            VersionedRead::Read {
                document, migrated, ..
            } => {
                let clean = normalise(&document);

                if migrated {
                    self.file.write(&clean.to_document())?;
                }

                clean
            }
            VersionedRead::Absent | VersionedRead::Corrupt { .. } => ServersConfig::default(),
        };

        Ok(&self.current)
    }

    pub fn read(&self) -> &ServersConfig {
        &self.current
    }

    pub fn frozen(&self) -> bool {
        self.file.frozen()
    }

    pub fn by_id(&self, id: &str) -> Option<&Server> {
        self.current.servers.iter().find(|server| server.id == id)
    }

    /// A newer version's file is left whole; the change still holds for this run.
    pub fn write(
        &mut self,
        patch: impl FnOnce(&ServersConfig) -> JsonObject,
    ) -> Result<&ServersConfig, ServersError> {
        if self.unreadable {
            self.reload()?;
        }

        if self.unreadable {
            return Err(ServersError::Unreadable(self.file.corrupt_path()));
        }

        let clean = normalise(&patch(&self.current));
        self.file.write(&clean.to_document())?;
        self.current = clean;

        Ok(&self.current)
    }
}
