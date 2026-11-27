use std::sync::Mutex;

use platform::PlatformBackup;

use crate::views::backups::problem::Problem;

const LISTED: &str = include_str!("../../../demo/backups/listed.json");

/// The demo's backups were made with this passphrase; `--demo` restores with it.
#[cfg(test)]
pub const DEMO_PASSPHRASE: &str = "demo-atelier-passphrase";

/// What the console knows of the organization's backups; the agent declares them there, the app reads and notes restores.
/// Each call may reach the network: it runs off the interface thread.
pub trait Console: Send + Sync {
    /// `None`: every backup of the organization.
    fn backups(&self, server: Option<&str>) -> Result<Vec<PlatformBackup>, Problem>;

    fn restored(&self, backup: &str, server: &str) -> Result<(), Problem>;

    /// The console's id of a server, as its agent tells it.
    fn server_id(&self, _server: &str, session: Option<String>) -> Option<String> {
        session
    }

    /// What the agent tells the console after a run, so a console held in memory follows.
    fn declared(&self, _backup: PlatformBackup) {}

    fn forgotten(&self, _id: &str) {}
}

/// The demo's console: the recorded backups, then what this run's backups and deletions told it.
pub struct DemoConsole {
    backups: Mutex<Vec<PlatformBackup>>,
}

impl DemoConsole {
    pub fn new() -> Self {
        let backups = serde_json::from_str(LISTED).unwrap_or_else(|error| {
            log::warn!("demo backups unreadable: {error}");
            Vec::new()
        });

        Self {
            backups: Mutex::new(backups),
        }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Vec<PlatformBackup>> {
        self.backups
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Console for DemoConsole {
    fn backups(&self, server: Option<&str>) -> Result<Vec<PlatformBackup>, Problem> {
        let mut listed: Vec<PlatformBackup> = self
            .held()
            .iter()
            .filter(|backup| server.is_none() || backup.server_id.as_deref() == server)
            .cloned()
            .collect();

        listed.sort_by(|a, b| b.declaration.created_at.cmp(&a.declaration.created_at));

        Ok(listed)
    }

    fn restored(&self, _: &str, _: &str) -> Result<(), Problem> {
        Ok(())
    }

    /// The demo agent names no console id: the app's own id stands for it.
    fn server_id(&self, server: &str, session: Option<String>) -> Option<String> {
        session.or_else(|| Some(server.to_owned()))
    }

    fn declared(&self, backup: PlatformBackup) {
        self.held().push(backup);
    }

    fn forgotten(&self, id: &str) {
        self.held().retain(|backup| backup.declaration.id != id);
    }
}
