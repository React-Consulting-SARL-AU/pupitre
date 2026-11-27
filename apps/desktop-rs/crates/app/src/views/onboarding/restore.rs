use std::rc::Rc;

use agent_client::CallError;
use contract::Event;
use contract::schema::{BackupPart, BackupRestoreDataResult};
use futures::channel::mpsc::UnboundedSender;
use gpui::{App, Global, Task};
use platform::PlatformBackup;
use serde_json::{Map, Value};

/// What a backup's configuration left on the machine: the catalogue takes it as its choice.
#[derive(Clone, Debug, PartialEq)]
pub struct RestoredSetup {
    pub backup_id: String,
    /// The data parts the hardening is followed by.
    pub parts: Vec<BackupPart>,
    pub selected: Vec<String>,
    pub values: Map<String, Value>,
    /// Secrets the restored machine holds: never drawn again.
    pub held: Map<String, Value>,
    pub deferred: Vec<String>,
}

/// The backups lot's restore, as the onboarding asks it: Electron's `useRestore` behind its bridge.
pub trait Restores {
    /// The organization's backups; an empty list also when the platform could not say.
    fn list(&self, cx: &mut App) -> Task<Result<Vec<PlatformBackup>, CallError>>;
    fn setup(
        &self,
        server: &str,
        backup_id: &str,
        passphrase: String,
        cx: &mut App,
    ) -> Task<Result<RestoredSetup, CallError>>;
    /// `passphrase` is `None` when the one typed at the setup is still held.
    fn data(
        &self,
        server: &str,
        backup_id: &str,
        parts: Vec<String>,
        passphrase: Option<String>,
        events: UnboundedSender<Event>,
        cx: &mut App,
    ) -> Task<Result<BackupRestoreDataResult, CallError>>;
    /// Lets go of a taken backup: its key leaves memory.
    fn abort(&self, server: &str, cx: &mut App);
}

struct Provided(Rc<dyn Restores>);

impl Global for Provided {}

/// The backups lot lays its restore here; until then the onboarding offers no backup and skips the data step.
pub fn provide(restores: Rc<dyn Restores>, cx: &mut App) {
    cx.set_global(Provided(restores));
}

pub fn restores(cx: &App) -> Option<Rc<dyn Restores>> {
    cx.try_global::<Provided>()
        .map(|provided| provided.0.clone())
}
