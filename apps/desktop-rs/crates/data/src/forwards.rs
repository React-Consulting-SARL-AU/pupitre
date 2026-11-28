use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::files::{JsonObject, VersionedFile, VersionedRead};
use crate::migrations::{FORWARDS_BASELINE, FORWARDS_MIGRATIONS};

const MAX_PORT: u64 = 65_535;

/// A forward opened again at every start and after every drop, until closed by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptForward {
    pub server_id: String,
    pub remote_port: u16,
    pub local_port: u16,
    pub label: String,
}

type Ports = Vec<(String, BTreeMap<u16, u16>)>;

fn port(value: &Value) -> Option<u16> {
    value
        .as_u64()
        .filter(|held| (1..=MAX_PORT).contains(held))
        .and_then(|held| u16::try_from(held).ok())
}

fn ports_of(document: &JsonObject) -> Ports {
    let Some(Value::Object(held)) = document.get("ports") else {
        return Vec::new();
    };

    held.iter()
        .filter_map(|(server_id, entries)| {
            let found: BTreeMap<u16, u16> = entries
                .as_object()?
                .iter()
                .filter_map(|(remote, local)| {
                    let remote = remote.parse::<u16>().ok().filter(|held| *held >= 1)?;

                    Some((remote, port(local)?))
                })
                .collect();

            (!found.is_empty()).then(|| (server_id.clone(), found))
        })
        .collect()
}

fn kept_of(document: &JsonObject) -> Vec<KeptForward> {
    let Some(Value::Array(held)) = document.get("kept") else {
        return Vec::new();
    };

    held.iter()
        .filter_map(|entry| {
            Some(KeptForward {
                server_id: entry.get("serverId")?.as_str()?.to_owned(),
                label: entry.get("label")?.as_str()?.to_owned(),
                remote_port: port(entry.get("remotePort")?)?,
                local_port: port(entry.get("localPort")?)?,
            })
        })
        .collect()
}

/// A database client saves `127.0.0.1:<port>`: a forward reopened on another port would break it.
pub struct ForwardMemory {
    file: VersionedFile,
    ports: Ports,
    kept: Vec<KeptForward>,
}

impl ForwardMemory {
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        let mut file = VersionedFile::new(path, FORWARDS_MIGRATIONS, FORWARDS_BASELINE);

        let document = match file.read()? {
            VersionedRead::Read { document, .. } => document,
            VersionedRead::Absent | VersionedRead::Corrupt { .. } => JsonObject::new(),
        };

        Ok(Self {
            ports: ports_of(&document),
            kept: kept_of(&document),
            file,
        })
    }

    pub fn recall(&self, server_id: &str, remote_port: u16) -> Option<u16> {
        self.ports
            .iter()
            .find(|(id, _)| id == server_id)
            .and_then(|(_, ports)| ports.get(&remote_port).copied())
    }

    pub fn remember(
        &mut self,
        server_id: &str,
        remote_port: u16,
        local_port: u16,
    ) -> io::Result<()> {
        if self.recall(server_id, remote_port) == Some(local_port) {
            return Ok(());
        }

        match self.ports.iter_mut().find(|(id, _)| id == server_id) {
            Some((_, ports)) => {
                ports.insert(remote_port, local_port);
            }
            None => self.ports.push((
                server_id.to_owned(),
                BTreeMap::from([(remote_port, local_port)]),
            )),
        }

        self.save()
    }

    pub fn forget(&mut self, server_id: &str) -> io::Result<()> {
        let before = self.ports.len();
        self.ports.retain(|(id, _)| id != server_id);

        if self.ports.len() == before {
            return Ok(());
        }

        self.save()
    }

    pub fn kept(&self) -> &[KeptForward] {
        &self.kept
    }

    pub fn keep(&mut self, forward: KeptForward) -> io::Result<()> {
        self.kept.retain(|entry| {
            entry.server_id != forward.server_id || entry.remote_port != forward.remote_port
        });
        self.kept.push(forward);

        self.save()
    }

    pub fn release(&mut self, server_id: &str, remote_port: u16) -> io::Result<()> {
        let before = self.kept.len();
        self.kept
            .retain(|entry| entry.server_id != server_id || entry.remote_port != remote_port);

        if self.kept.len() == before {
            return Ok(());
        }

        self.save()
    }

    fn save(&mut self) -> io::Result<()> {
        let kept: Vec<Value> = self
            .kept
            .iter()
            .map(|entry| {
                json!({
                    "label": entry.label,
                    "localPort": entry.local_port,
                    "remotePort": entry.remote_port,
                    "serverId": entry.server_id,
                })
            })
            .collect();

        let ports: JsonObject = self
            .ports
            .iter()
            .map(|(id, ports)| {
                let entries: JsonObject = ports
                    .iter()
                    .map(|(remote, local)| (remote.to_string(), Value::from(*local)))
                    .collect();

                (id.clone(), Value::Object(entries))
            })
            .collect();

        let mut document = JsonObject::new();
        document.insert("kept".to_owned(), Value::Array(kept));
        document.insert("ports".to_owned(), Value::Object(ports));

        self.file.write(&document).map(|_| ())
    }
}
