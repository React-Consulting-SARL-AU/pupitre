//! Electron's `backups-run.ts` (restore half) and `backups.ts` restore handlers: a backup unlocked on this computer,
//! then its configuration and its data brought back by the agent, the private key on the secrets line only.

use std::collections::HashMap;
use std::sync::Arc;

use agent_client::{AgentClient, Call};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use contract::Event;
use contract::schema::{
    BackupLocation, BackupPart, BackupRestoreDataResult, BackupRestoreSetupResult, BackupRunResult,
    True,
};
use futures::channel::mpsc::UnboundedSender;
use gpui::{App, BackgroundExecutor, Global};
use platform::PlatformBackup;
use serde_json::{Value, json};

use crate::views::backups::connection::{Reach, derive};
use crate::views::backups::problem::Problem;

const KEY_BYTES: usize = contract::schema::BACKUP_KDF_KEY_BYTES as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Verify,
    Save,
    Setup,
    Install,
    Extra,
    Data,
}

impl Phase {
    pub const ALL: [Self; 6] = [
        Self::Verify,
        Self::Save,
        Self::Setup,
        Self::Install,
        Self::Extra,
        Self::Data,
    ];
}

pub enum Update {
    Phase(Phase),
    Event(Event),
}

/// Held in memory from setup to data so the passphrase is typed once; zeroed when let go.
pub struct Unlocked {
    pub backup: PlatformBackup,
    private_key: [u8; KEY_BYTES],
}

impl Drop for Unlocked {
    fn drop(&mut self) {
        self.private_key.fill(0);
        std::hint::black_box(&self.private_key);
    }
}

/// The key derived for a restore lives here alone, per server: never on disk, in a store or a view.
#[derive(Default)]
struct Keys(HashMap<String, Arc<Unlocked>>);

impl Global for Keys {}

pub fn remember(server: &str, unlocked: Unlocked, cx: &mut App) {
    cx.default_global::<Keys>()
        .0
        .insert(server.to_owned(), Arc::new(unlocked));
}

pub fn recall(server: &str, cx: &App) -> Option<Arc<Unlocked>> {
    cx.try_global::<Keys>()?.0.get(server).cloned()
}

pub fn forget(server: &str, cx: &mut App) {
    cx.default_global::<Keys>().0.remove(server);
}

pub fn part_key(part: &BackupPart) -> &str {
    match part {
        BackupPart::Setup(part) => &part.key,
        BackupPart::Home(part) => &part.key,
        BackupPart::Database(part) => &part.key,
        BackupPart::Project(part) => &part.key,
        BackupPart::Path(part) => &part.key,
    }
}

/// Everything but the configuration, which `backup.restore.setup` already put in place.
pub fn data_parts(parts: &[BackupPart]) -> Vec<String> {
    parts
        .iter()
        .filter(|part| !matches!(part, BackupPart::Setup(_)))
        .map(|part| part_key(part).to_owned())
        .collect()
}

pub fn location_of(backup: &PlatformBackup) -> BackupLocation {
    let location = &backup.declaration.location;

    BackupLocation {
        endpoint: location.endpoint.clone(),
        region: location.region.clone(),
        bucket: location.bucket.clone(),
        key: location.key.clone(),
        path_style: location.path_style,
        sha256: Some(location.sha256.clone()),
    }
}

/// Checked here against the backup's public key: a wrong passphrase never reaches the machine.
pub fn unlock(
    backups: &[PlatformBackup],
    id: &str,
    passphrase: &str,
    derive: &dyn Fn(&str, &[u8]) -> contract::backup::BackupIdentity,
) -> Result<Unlocked, Problem> {
    let backup = backups
        .iter()
        .find(|one| one.declaration.id == id)
        .ok_or_else(|| Problem::Unknown(id.to_owned()))?;
    let salt = STANDARD
        .decode(&backup.declaration.kdf_salt)
        .map_err(|_| Problem::PassphraseWrong)?;
    let mut derived = derive(passphrase, &salt);
    let matches = STANDARD.encode(derived.recipient) == backup.declaration.recipient;
    let unlocked = Unlocked {
        backup: backup.clone(),
        private_key: derived.private_key,
    };

    derived.private_key.fill(0);

    if matches {
        Ok(unlocked)
    } else {
        Err(Problem::PassphraseWrong)
    }
}

fn secrets_of(secret: &str, access_key_id: &str, unlocked: &Unlocked) -> Value {
    json!({
        "access_key_id": access_key_id,
        "secret_access_key": secret,
        "private_key": STANDARD.encode(unlocked.private_key),
    })
}

fn relay(updates: &UnboundedSender<Update>) -> Call {
    let updates = updates.clone();

    Call::new().on_event(move |event| {
        let _ = updates.unbounded_send(Update::Event(event));
    })
}

/// The agent client, the connection and the console, with the executor that keeps blocking work off the interface.
#[derive(Clone)]
pub struct Restorer {
    pub client: Arc<AgentClient>,
    pub reach: Reach,
    pub executor: BackgroundExecutor,
}

impl Restorer {
    pub async fn organization_backups(&self) -> Result<Vec<PlatformBackup>, Problem> {
        let console = self.reach.console.clone();

        self.executor
            .spawn(async move { console.map_or(Ok(Vec::new()), |console| console.backups(None)) })
            .await
    }

    pub async fn server_backups(&self, server: &str) -> Result<Vec<PlatformBackup>, Problem> {
        let console = self.reach.console.clone();
        let session = self
            .client
            .session(server)
            .and_then(|hello| hello.server_id);
        let server = server.to_owned();

        self.executor
            .spawn(async move {
                let Some(console) = console else {
                    return Ok(Vec::new());
                };
                let id = console
                    .server_id(&server, session)
                    .ok_or(Problem::Unenrolled)?;

                console.backups(Some(&id))
            })
            .await
    }

    async fn held(&self) -> Result<(String, String), Problem> {
        let reach = self.reach.clone();

        self.executor
            .spawn(async move { reach.held() })
            .await?
            .map(|held| (held.secret, held.view.storage.access_key_id))
            .ok_or(Problem::ConnectionAbsent)
    }

    pub async fn unlock(&self, backup_id: &str, passphrase: String) -> Result<Unlocked, Problem> {
        let backups = self.organization_backups().await?;
        let id = backup_id.to_owned();

        self.executor
            .spawn(async move { unlock(&backups, &id, &passphrase, &derive) })
            .await
    }

    /// The save before a revert runs only once the passphrase is known good: a typo must not cost a long backup.
    pub async fn setup(
        &self,
        server: &str,
        backup_id: &str,
        passphrase: String,
        revert: bool,
        save_first: bool,
        updates: UnboundedSender<Update>,
    ) -> Result<(BackupRestoreSetupResult, Unlocked), Problem> {
        let (secret, access_key_id) = self.held().await?;
        let unlocked = self.unlock(backup_id, passphrase).await?;

        if save_first {
            let _ = updates.unbounded_send(Update::Phase(Phase::Save));
            self.client
                .call::<BackupRunResult>(server, "backup.run", json!({}), relay(&updates))
                .await?;
        }

        let _ = updates.unbounded_send(Update::Phase(Phase::Setup));

        let mut params = json!({
            "location": location_of(&unlocked.backup),
            "secrets_stdin": True,
        });

        if revert {
            params["revert"] = json!(true);
        }

        let answer = self
            .client
            .call::<BackupRestoreSetupResult>(
                server,
                "backup.restore.setup",
                params,
                relay(&updates).secrets(secrets_of(&secret, &access_key_id, &unlocked)),
            )
            .await?;

        Ok((answer, unlocked))
    }

    /// A failure after the data is back costs a stale console, nothing else.
    pub async fn data(
        &self,
        server: &str,
        parts: Vec<String>,
        unlocked: Arc<Unlocked>,
        updates: UnboundedSender<Update>,
    ) -> Result<BackupRestoreDataResult, Problem> {
        if parts.is_empty() {
            return Err(Problem::PartsNone);
        }

        let (secret, access_key_id) = self.held().await?;
        let backup_id = unlocked.backup.declaration.id.clone();
        let params = json!({
            "location": location_of(&unlocked.backup),
            "parts": parts,
            "secrets_stdin": True,
        });

        let answer = self
            .client
            .call::<BackupRestoreDataResult>(
                server,
                "backup.restore.data",
                params,
                relay(&updates).secrets(secrets_of(&secret, &access_key_id, &unlocked)),
            )
            .await?;

        drop(unlocked);

        let _ = self
            .client
            .request(server, "platform.sync", None, Call::new())
            .await;

        let console = self.reach.console.clone();
        let session = self
            .client
            .session(server)
            .and_then(|hello| hello.server_id);
        let server = server.to_owned();

        self.executor
            .spawn(async move {
                if let Some(console) = console
                    && let Some(id) = console.server_id(&server, session)
                {
                    let _ = console.restored(&backup_id, &id);
                }
            })
            .await;

        Ok(answer)
    }

    pub async fn abort(&self, server: &str) -> Result<(), Problem> {
        self.client
            .request(server, "backup.restore.abort", None, Call::new())
            .await?;

        Ok(())
    }
}
