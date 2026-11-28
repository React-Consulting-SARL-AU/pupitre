use std::sync::Arc;

use data::servers::{Server, ServersConfig};
use gpui::{App, AppContext, Context, Entity, Global, Task};
use platform::{Account, AccountError, FleetMergeInput, FleetServer, ServerGrant, merge_fleet};

use crate::runtime::sudo::SudoPasswords;
use crate::runtime::{Runtime, Source};
use crate::stores::account::AccountArea;
use crate::views::servers::ServersArea;

/// The device key as Electron named it among the keys: granted servers open with it alone.
const DEVICE_KEY: [&str; 2] = ["keys", "device"];

/// What the fleet asks of the platform account.
pub trait Granting: Send + Sync {
    fn granted(&self) -> Result<Vec<FleetServer>, AccountError>;
    /// The platform's row first: a local removal would lose the only handle able to erase it.
    fn forget(&self, platform_id: &str) -> Result<(), AccountError>;
}

impl Granting for Account {
    fn granted(&self) -> Result<Vec<FleetServer>, AccountError> {
        self.fleet()
    }

    fn forget(&self, platform_id: &str) -> Result<(), AccountError> {
        self.forget_server(platform_id)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum FleetState {
    Idle,
    Reading,
    Read(Vec<FleetServer>),
    Failed(AccountError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opening {
    Idle,
    /// The console has not pushed the key yet: the next read opens it.
    Waiting(String),
    Opened(String),
    /// Withdrawn between the read and the press.
    Refused(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Removal {
    Idle,
    Working(String),
    Refused {
        server_id: String,
        error: AccountError,
    },
}

/// Electron's `useFleet`: the servers the platform grants, merged into this computer's list.
pub struct Fleet {
    pub state: FleetState,
    pub opening: Opening,
    pub removal: Removal,
    source: Option<Arc<dyn Granting>>,
    reading: Option<Task<()>>,
    removing: Option<Task<()>>,
}

struct Held(Entity<Fleet>);

impl Global for Held {}

/// A released grant keeps its local entry but no longer counts as granted.
pub fn granted_servers(config: &ServersConfig) -> Vec<(Server, ServerGrant)> {
    config
        .servers
        .iter()
        .filter_map(|server| {
            ServerGrant::read(server)
                .filter(|grant| !grant.gone())
                .map(|grant| (server.clone(), grant))
        })
        .collect()
}

impl Fleet {
    /// The demo has no account: nothing is granted there.
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let source: Option<Arc<dyn Granting>> = match Runtime::get(cx).source {
            Source::Demo => None,
            Source::Own(_) | Source::Electron(_) => Some(AccountArea::get(cx).read(cx).platform()),
        };

        Self::provide(source, cx)
    }

    pub fn provide(source: Option<Arc<dyn Granting>>, cx: &mut App) -> Entity<Self> {
        let fleet = cx.new(|_| Self {
            state: FleetState::Idle,
            opening: Opening::Idle,
            removal: Removal::Idle,
            source,
            reading: None,
            removing: None,
        });

        cx.set_global(Held(fleet.clone()));
        fleet
    }

    pub fn granted(&self) -> &[FleetServer] {
        match &self.state {
            FleetState::Read(granted) => granted,
            _ => &[],
        }
    }

    /// Still granted but hidden here, so an accidental removal has a way back.
    pub fn dismissed(&self, config: &ServersConfig) -> usize {
        self.granted()
            .iter()
            .filter(|server| config.dismissed.contains(&server.id))
            .count()
    }

    pub fn unreachable(&self) -> usize {
        self.granted()
            .iter()
            .filter(|server| server.host.is_none())
            .count()
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else {
            return;
        };

        if self.state == FleetState::Idle {
            self.state = FleetState::Reading;
            cx.notify();
        }

        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = cx
                .background_executor()
                .spawn(async move { source.granted() })
                .await;

            let _ = this.update(cx, |fleet, cx| fleet.merge(answer, cx));
        }));
    }

    fn merge(&mut self, answer: Result<Vec<FleetServer>, AccountError>, cx: &mut Context<Self>) {
        let granted = match answer {
            Ok(granted) => granted,
            Err(error) => {
                self.state = FleetState::Failed(error);
                cx.notify();
                return;
            }
        };

        let area = ServersArea::get(cx);
        let device_key = Runtime::data_folder(cx)
            .map(|folder| folder.join(DEVICE_KEY[0]).join(DEVICE_KEY[1]))
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let config = area.read(cx).config.clone();
        let merged = merge_fleet(&FleetMergeInput {
            local: &config.servers,
            active: config.active.as_deref(),
            granted: &granted,
            dismissed: &config.dismissed,
            device_key_path: &device_key,
        });

        for released in &merged.released {
            SudoPasswords::get(cx).forget(released, cx);
        }

        if merged.changed {
            area.update(cx, |area, cx| area.adopt(merged.config, cx));
        }

        self.state = FleetState::Read(granted);
        cx.notify();

        if let Opening::Waiting(server_id) = self.opening.clone() {
            self.open(&server_id, cx);
        }
    }

    /// While the key is pending nothing is asked of the platform; the next read resumes the open.
    pub fn open(&mut self, server_id: &str, cx: &mut Context<Self>) {
        let area = ServersArea::get(cx);
        let Some((_, grant)) = granted_servers(&area.read(cx).config)
            .into_iter()
            .find(|(server, _)| server.id == server_id)
        else {
            return;
        };

        self.opening = if grant.withdrawn() {
            Opening::Refused(server_id.to_owned())
        } else if grant.pending() {
            Opening::Waiting(server_id.to_owned())
        } else {
            area.update(cx, |area, cx| area.note_opened(server_id, cx));
            Opening::Opened(server_id.to_owned())
        };
        cx.notify();
    }

    pub fn restore(&mut self, cx: &mut Context<Self>) {
        ServersArea::get(cx).update(cx, |area, cx| area.restore_dismissed(cx));
        self.read(cx);
    }

    /// Delete everywhere: the platform erases its row, then this computer forgets the server.
    pub fn forget(&mut self, server_id: &str, cx: &mut Context<Self>) {
        let area = ServersArea::get(cx);
        let platform_id = area
            .read(cx)
            .server(server_id)
            .and_then(ServerGrant::read)
            .map(|grant| grant.id);
        let source = self.source.clone();
        let id = server_id.to_owned();

        self.removal = Removal::Working(id.clone());
        cx.notify();

        self.removing = Some(cx.spawn(async move |this, cx| {
            let answer = match (platform_id, source) {
                (Some(platform_id), Some(source)) => {
                    cx.background_executor()
                        .spawn(async move { source.forget(&platform_id) })
                        .await
                }
                _ => Ok(()),
            };

            let _ = this.update(cx, |fleet, cx| {
                fleet.removal = match answer {
                    Ok(()) => {
                        area.update(cx, |area, cx| area.remove(&id, cx));
                        Removal::Idle
                    }
                    Err(error) => Removal::Refused {
                        server_id: id,
                        error,
                    },
                };
                cx.notify();
            });
        }));
    }

    pub fn forget_removal(&mut self, cx: &mut Context<Self>) {
        self.removal = Removal::Idle;
        cx.notify();
    }
}
