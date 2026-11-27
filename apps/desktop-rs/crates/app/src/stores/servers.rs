use data::servers::ServersStore;
use gpui::{App, AppContext, Context, Entity, EventEmitter, Global};
use serde_json::Value;

use crate::fleet::{Fleet, Server};
use crate::runtime::Runtime;

/// Another server became the one driven: the stores of the previous one let go.
pub struct Switched;

/// The servers this computer holds, and the one being driven.
pub struct Servers {
    fleet: Fleet,
    active: Option<String>,
    switching: bool,
    store: Option<ServersStore>,
}

impl EventEmitter<Switched> for Servers {}

struct Held(Entity<Servers>);

impl Global for Held {}

impl Servers {
    /// `store` is our own folder's file; without it (demo, Electron's folder) a switch holds for the run.
    pub fn init(fleet: Fleet, store: Option<ServersStore>, cx: &mut App) {
        let active = fleet
            .active
            .clone()
            .filter(|id| fleet.servers.iter().any(|server| &server.id == id))
            .or_else(|| fleet.servers.first().map(|server| server.id.clone()));

        let servers = cx.new(|_| Self {
            fleet,
            active,
            switching: false,
            store,
        });

        cx.set_global(Held(servers));
    }

    pub fn get(cx: &App) -> Entity<Self> {
        cx.global::<Held>().0.clone()
    }

    pub fn list(&self) -> &[Server] {
        &self.fleet.servers
    }

    pub fn active(&self) -> Option<&str> {
        self.active.as_deref()
    }

    pub fn server(&self) -> Option<&Server> {
        let active = self.active.as_deref()?;

        self.fleet.servers.iter().find(|server| server.id == active)
    }

    pub fn switching(&self) -> bool {
        self.switching
    }

    pub fn activate(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.active.as_deref() == Some(id) || !self.list().iter().any(|server| server.id == id) {
            return;
        }

        self.active = Some(id.to_owned());
        self.switching = false;

        if let Some(store) = self.store.as_mut() {
            let written = store.write(|config| {
                let mut document = config.to_document();

                document.insert("active".to_owned(), Value::from(id));
                document
            });

            if let Err(error) = written {
                log::warn!("the active server was not written: {error}");
            }
        }

        cx.emit(Switched);
        cx.notify();
    }

    /// The servers area wrote the list (added, renamed, edited, removed, account switched): read it again, and let
    /// every connection see it at once.
    pub fn replace(&mut self, fleet: Fleet, cx: &mut Context<Self>) {
        if let Some(store) = self.store.as_mut()
            && let Err(error) = store.reload()
        {
            log::warn!("servers.json not read again: {error}");
        }

        if let Ok(mut held) = Runtime::get(cx).servers.write() {
            held.clone_from(&fleet.servers);
        }

        let kept = self
            .active
            .clone()
            .filter(|id| fleet.servers.iter().any(|server| &server.id == id));
        let active = kept
            .clone()
            .or_else(|| fleet.active.clone())
            .or_else(|| fleet.servers.first().map(|server| server.id.clone()));

        self.fleet = fleet;

        if active != self.active {
            self.active = active;
            cx.emit(Switched);
        }

        cx.notify();
    }

    pub fn set_switching(&mut self, switching: bool, cx: &mut Context<Self>) {
        if self.switching != switching {
            self.switching = switching;
            cx.notify();
        }
    }
}
