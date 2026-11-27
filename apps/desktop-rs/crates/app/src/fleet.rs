use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use agent_client::{SshTarget, serve_as};
use serde::Deserialize;

/// The revision of `servers.json` this reader knows (`servers-migrations.ts`); a newer file is read, never trusted to the letter.
pub const SERVERS_REVISION: u64 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    App,
    System,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Organization {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Grant {
    /// The console's id of this server, noted when it was enrolled.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub organization: Option<Organization>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub user: String,
    pub origin: Origin,
    /// The SSH name the reader chose (`ssh <slug>` in a terminal, an editor's remote host).
    #[serde(default)]
    pub slug: Option<String>,
    /// The private key the app's ssh block names; none for a system host.
    #[serde(default, rename = "keyPath")]
    pub key_path: Option<PathBuf>,
    #[serde(default)]
    pub grant: Option<Grant>,
}

/// The servers as the launcher sees them at connect time: `Servers` rewrites it when the list changes.
pub type SharedServers = Arc<RwLock<Vec<Server>>>;

impl Server {
    /// What a person types after `ssh`: the system's host, or the app's block by its chosen name or alias.
    pub fn ssh_name(&self) -> String {
        match self.origin {
            Origin::System => self.host.clone(),
            Origin::App => self
                .slug
                .clone()
                .unwrap_or_else(|| format!("pupitre-{}", self.id)),
        }
    }

    /// What `ssh` is told: the app's own block by its alias, or the system's host as named.
    pub fn target(&self, config: &Path) -> SshTarget {
        let args = match self.origin {
            Origin::System => vec![self.host.clone()],
            Origin::App => vec![
                "-F".to_owned(),
                config.display().to_string(),
                format!("pupitre-{}", self.id),
            ],
        };

        SshTarget {
            args,
            remote: serve_as(&self.user),
        }
    }

    pub fn organization(&self) -> Option<&str> {
        self.grant
            .as_ref()?
            .organization
            .as_ref()
            .map(|organization| organization.name.as_str())
    }

    pub fn platform_id(&self) -> Option<&str> {
        self.grant.as_ref()?.id.as_deref()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Fleet {
    #[serde(default, rename = "version")]
    pub revision: u64,
    #[serde(default)]
    pub servers: Vec<Server>,
    #[serde(default)]
    pub active: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("{0} holds no servers.json: is it the data folder of the Pupitre app?")]
    Missing(PathBuf),
    #[error("{path} could not be read: {reason}")]
    Unreadable { path: PathBuf, reason: String },
}

/// Read only: nothing here writes into the Electron app's folder, nor migrates what it finds.
pub fn read_fleet(folder: &Path) -> Result<Fleet, DataError> {
    let path = folder.join("servers.json");

    if !path.exists() {
        return Err(DataError::Missing(folder.to_path_buf()));
    }

    let text = std::fs::read_to_string(&path).map_err(|error| DataError::Unreadable {
        path: path.clone(),
        reason: error.to_string(),
    })?;

    let fleet: Fleet = serde_json::from_str(&text).map_err(|error| DataError::Unreadable {
        path: path.clone(),
        reason: error.to_string(),
    })?;

    if fleet.revision > SERVERS_REVISION {
        log::warn!(
            "{} is at revision {}, newer than the {SERVERS_REVISION} this build knows",
            path.display(),
            fleet.revision
        );
    }

    Ok(fleet)
}

pub fn ssh_config(folder: &Path) -> PathBuf {
    folder.join("ssh").join("config")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVERS: &str = r#"{
      "version": 4,
      "active": "cmabc",
      "dismissed": [],
      "servers": [
        { "id": "cmabc", "name": "Atelier", "host": "203.0.113.4", "port": 22, "user": "dev",
          "origin": "app", "slug": "atelier", "keyPath": "/k", "hostFingerprint": "SHA256:x",
          "grant": { "id": "g", "status": "active", "keyReady": true, "listed": true, "adopted": false,
                     "opened": true, "organization": { "id": "o", "name": "Studio" } } },
        { "id": "cmdef", "name": "Old box", "host": "oldbox", "port": 22, "user": "", "origin": "system" }
      ]
    }"#;

    #[test]
    fn reads_the_servers_the_electron_app_wrote() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));

        std::fs::write(folder.path().join("servers.json"), SERVERS)
            .unwrap_or_else(|error| panic!("{error}"));

        let fleet = read_fleet(folder.path()).unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(fleet.revision, 4);
        assert_eq!(fleet.active.as_deref(), Some("cmabc"));
        assert_eq!(fleet.servers[0].organization(), Some("Studio"));
        assert_eq!(fleet.servers[0].platform_id(), Some("g"));
        assert_eq!(fleet.servers[0].key_path, Some(PathBuf::from("/k")));
        assert_eq!(fleet.servers[1].origin, Origin::System);
        assert_eq!(fleet.servers[1].key_path, None);
    }

    #[test]
    fn an_app_server_is_reached_through_the_app_config_and_its_alias() {
        let fleet: Fleet = serde_json::from_str(SERVERS).unwrap_or_default();
        let config = Path::new("/data/ssh/config");

        assert_eq!(
            fleet.servers[0].target(config),
            SshTarget {
                args: vec![
                    "-F".into(),
                    "/data/ssh/config".into(),
                    "pupitre-cmabc".into()
                ],
                remote: "sudo -n pupitred serve".into(),
            }
        );
        assert_eq!(
            fleet.servers[1].target(config).args,
            vec!["oldbox".to_owned()]
        );
    }

    #[test]
    fn a_folder_without_servers_is_named() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));

        assert!(matches!(
            read_fleet(folder.path()),
            Err(DataError::Missing(_))
        ));
    }
}
