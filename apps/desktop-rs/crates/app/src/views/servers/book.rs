use std::path::PathBuf;

use data::servers::{Server, ServersConfig, ServersStore};
use data::ssh_config::{RenderOptions, SshPaths, SshServer, app_ssh_paths};
use data::ssh_files::{ensure_link, write_ssh_config};
use serde_json::Value;

/// Where this computer's list of servers is kept, and where the keys and the ssh config it needs live.
pub trait Book {
    fn config(&self) -> ServersConfig;
    fn paths(&self) -> &SshPaths;

    /// Host keys are pinned in the file itself; a run that writes nothing pins nothing.
    fn servers_file(&self) -> Option<PathBuf> {
        None
    }

    /// The file as another writer (a host key pinned off the interface thread) left it.
    fn reload(&mut self) -> ServersConfig {
        self.config()
    }

    fn write(&mut self, servers: Vec<Server>) -> Result<ServersConfig, String> {
        self.write_all(servers, None)
    }

    /// `dismissed` is the platform's grants hidden on this computer; `None` leaves that list as it is.
    fn write_all(
        &mut self,
        servers: Vec<Server>,
        dismissed: Option<Vec<String>>,
    ) -> Result<ServersConfig, String>;
}

/// Our own folder: `servers.json` through its revision, and the ssh config rendered again after every change.
pub struct FileBook {
    store: ServersStore,
    file: PathBuf,
    paths: SshPaths,
}

impl FileBook {
    pub fn open(folder: PathBuf, home: PathBuf) -> std::io::Result<Self> {
        let file = folder.join("servers.json");
        let store = ServersStore::open(&file)?;

        Ok(Self {
            store,
            file,
            paths: app_ssh_paths(&folder, &home),
        })
    }
}

impl Book for FileBook {
    fn config(&self) -> ServersConfig {
        self.store.read().clone()
    }

    fn paths(&self) -> &SshPaths {
        &self.paths
    }

    fn servers_file(&self) -> Option<PathBuf> {
        Some(self.file.clone())
    }

    fn reload(&mut self) -> ServersConfig {
        if let Err(error) = self.store.reload() {
            log::warn!("servers.json was not read again: {error}");
        }

        self.config()
    }

    fn write_all(
        &mut self,
        servers: Vec<Server>,
        dismissed: Option<Vec<String>>,
    ) -> Result<ServersConfig, String> {
        let kept = servers.clone();
        let written = self
            .store
            .write(move |current| {
                let mut document = ServersConfig {
                    servers: kept,
                    dismissed: dismissed.unwrap_or_else(|| current.dismissed.clone()),
                    ..current.clone()
                }
                .to_document();
                let ids: Vec<&str> = document
                    .get("servers")
                    .and_then(Value::as_array)
                    .map(|servers| {
                        servers
                            .iter()
                            .filter_map(|server| server.get("id").and_then(Value::as_str))
                            .collect()
                    })
                    .unwrap_or_default();

                if !current
                    .active
                    .as_deref()
                    .is_some_and(|active| ids.contains(&active))
                {
                    let first = ids.first().map_or(Value::Null, |id| Value::from(*id));

                    document.insert("active".to_owned(), first);
                }

                document
            })
            .map_err(|error| error.to_string())?
            .clone();

        let ssh: Vec<SshServer> = written.servers.iter().map(Server::ssh).collect();
        let link = ensure_link(&self.paths);
        let options = RenderOptions {
            multiplexes: false,
            control: None,
            reserved: &[],
            link: link.as_deref(),
        };

        write_ssh_config(&ssh, &self.paths, &options).map_err(|error| error.to_string())?;

        Ok(written)
    }
}

/// The demo and the Electron folder: the list holds for the run and nothing is written beside them.
pub struct RunBook {
    config: ServersConfig,
    paths: SshPaths,
}

impl RunBook {
    pub fn new(config: ServersConfig, scratch: PathBuf) -> Self {
        Self {
            config,
            paths: app_ssh_paths(&scratch, &scratch),
        }
    }
}

impl Book for RunBook {
    fn config(&self) -> ServersConfig {
        self.config.clone()
    }

    fn paths(&self) -> &SshPaths {
        &self.paths
    }

    fn write_all(
        &mut self,
        servers: Vec<Server>,
        dismissed: Option<Vec<String>>,
    ) -> Result<ServersConfig, String> {
        let active = self
            .config
            .active
            .clone()
            .filter(|active| servers.iter().any(|server| &server.id == active))
            .or_else(|| servers.first().map(|server| server.id.clone()));

        self.config = ServersConfig {
            servers,
            active,
            dismissed: dismissed.unwrap_or_else(|| self.config.dismissed.clone()),
        };

        Ok(self.config.clone())
    }
}
