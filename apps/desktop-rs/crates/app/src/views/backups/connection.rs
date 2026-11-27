//! Electron's `useBackupConnection` and `backups.ts` connect handlers: the bucket this computer sends its servers'
//! backups to, its secret key in the keychain, and the organization's identity.

use std::sync::Arc;
use std::time::Duration;

use contract::backup::{default_iterations, derive_backup_identity};
use data::backup::{BackupConnectionInput, BackupConnectionView, HeldBackup, backup_view_of};
use data::connections::ConnectionAccount;
use gpui::{App, AppContext, Context, Entity, Global, Task};
use platform::{ProbeDeps, ProbeRefusal, probe_bucket};
use serde_json::{Map, Value};

use crate::runtime::{Runtime, Source};
use crate::views::backups::connect::{
    ConnectDeps, OrganizationIdentity, Probe, connect_backup, probe_connection, system_random,
};
use crate::views::backups::console::Console;
use crate::views::backups::problem::Problem;
use crate::views::catalog::manifest::Module;
use crate::views::connections::held::Holder;
use crate::views::connections::store::ConnectionsStore;

const BACKUP_KIND: &str = data::backup::BACKUP_KIND;

/// Where the connection is kept: the secret key in the vault, the bucket and the identity beside it.
pub trait Keeper: Send + Sync {
    fn held(&self) -> Result<Option<HeldBackup>, String>;
    fn keep(&self, view: &BackupConnectionView, secret: &str) -> Result<(), String>;
    fn forget(&self) -> Result<(), String>;
}

/// The connections' own holder, so an install's managed values read the same bucket: on disk and in the
/// keychain for the own folder, for the run otherwise.
pub struct HolderKeeper(pub Arc<Holder>);

fn settings_of(view: &BackupConnectionView) -> Map<String, Value> {
    let storage = &view.storage;

    [
        ("access_key_id", Value::from(storage.access_key_id.clone())),
        ("bucket", storage.bucket.clone().into()),
        ("endpoint", storage.endpoint.clone().into()),
        ("path_style", storage.path_style.into()),
        ("prefix", storage.prefix.clone().into()),
        ("region", storage.region.clone().into()),
        ("recipient", view.recipient.clone().into()),
        ("kdf_salt", view.kdf_salt.clone().into()),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

impl Keeper for HolderKeeper {
    fn held(&self) -> Result<Option<HeldBackup>, String> {
        let Some(view) = backup_view_of(&self.0.record(BACKUP_KIND).settings) else {
            return Ok(None);
        };

        Ok(self
            .0
            .token(BACKUP_KIND)
            .map(|secret| HeldBackup { view, secret }))
    }

    fn keep(&self, view: &BackupConnectionView, secret: &str) -> Result<(), String> {
        let account = ConnectionAccount {
            id: view.storage.bucket.clone(),
            name: view.storage.bucket.clone(),
        };

        self.0
            .keep(BACKUP_KIND, secret, Some(&account), Some(settings_of(view)))
    }

    fn forget(&self) -> Result<(), String> {
        self.0.clear(BACKUP_KIND)
    }
}

pub struct S3Probe;

impl Probe for S3Probe {
    fn probe(&self, storage: &platform::BackupStorage, secret: &str) -> Result<(), ProbeRefusal> {
        let now_ms = || chrono::Utc::now().timestamp_millis();
        let random = || {
            let mut bytes = [0u8; 4];

            system_random(&mut bytes);
            bytes.iter().map(|byte| format!("{byte:02x}")).collect()
        };

        probe_bucket(
            storage,
            secret,
            &ProbeDeps {
                now_ms: &now_ms,
                random: &random,
            },
        )
    }
}

/// The demo's bucket: it takes its time, and a bucket named for a refusal answers with it.
pub struct DemoProbe;

const DEMO_PROBE_WAIT: Duration = Duration::from_millis(700);

impl Probe for DemoProbe {
    fn probe(&self, storage: &platform::BackupStorage, _: &str) -> Result<(), ProbeRefusal> {
        std::thread::sleep(DEMO_PROBE_WAIT);

        match storage.bucket.as_str() {
            bucket if bucket.contains("missing") => Err(ProbeRefusal::Bucket),
            bucket if bucket.contains("denied") => Err(ProbeRefusal::Denied),
            bucket if bucket.contains("readonly") => Err(ProbeRefusal::Delete),
            bucket if bucket.contains("skewed") => Err(ProbeRefusal::Clock),
            _ if storage.access_key_id.contains("unknown") => Err(ProbeRefusal::KeyId),
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    Reading,
    Read(Option<BackupConnectionView>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Identity {
    Reading,
    Read(Option<OrganizationIdentity>),
    Failed(Problem),
}

pub fn derive(passphrase: &str, salt: &[u8]) -> contract::backup::BackupIdentity {
    derive_backup_identity(passphrase, salt, default_iterations())
}

/// What a connect needs that lives off the interface thread.
#[derive(Clone)]
pub struct Reach {
    pub keeper: Arc<dyn Keeper>,
    pub probe: Arc<dyn Probe>,
    pub console: Option<Arc<dyn Console>>,
}

impl Reach {
    fn identity(&self) -> Result<Option<OrganizationIdentity>, Problem> {
        deps(self, None).identity()
    }

    pub fn held(&self) -> Result<Option<HeldBackup>, Problem> {
        self.keeper.held().map_err(Problem::Kept)
    }
}

pub struct BackupConnection {
    reach: Reach,
    pub held: Held,
    pub identity: Identity,
    pub probing: bool,
    pub saving: bool,
    pub problem: Option<Problem>,
    reading: Option<Task<()>>,
    working: Option<Task<()>>,
}

struct Shared(Entity<BackupConnection>);

impl Global for Shared {}

impl BackupConnection {
    pub fn existing(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<Shared>().map(|held| held.0.clone())
    }

    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Shared>() {
            return held.0.clone();
        }

        let console = super::console(cx);
        let keeper = Arc::new(HolderKeeper(ConnectionsStore::get(cx).read(cx).holder()));
        let probe: Arc<dyn Probe> = match &Runtime::get(cx).source {
            Source::Own(_) | Source::Electron(_) => Arc::new(S3Probe),
            Source::Demo => Arc::new(DemoProbe),
        };

        Self::install(
            Reach {
                keeper,
                probe,
                console,
            },
            cx,
        )
    }

    pub fn install(reach: Reach, cx: &mut App) -> Entity<Self> {
        let connection = cx.new(|_| Self {
            reach,
            held: Held::Reading,
            identity: Identity::Reading,
            probing: false,
            saving: false,
            problem: None,
            reading: None,
            working: None,
        });

        cx.set_global(Shared(connection.clone()));
        connection
    }

    pub fn reach(&self) -> &Reach {
        &self.reach
    }

    pub fn view(&self) -> Option<&BackupConnectionView> {
        match &self.held {
            Held::Read(view) => view.as_ref(),
            Held::Reading => None,
        }
    }

    pub fn busy(&self) -> bool {
        self.probing || self.saving
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        let reach = self.reach.clone();

        self.reading = Some(cx.spawn(async move |this, cx| {
            let (held, identity) = cx
                .background_executor()
                .spawn(async move { (reach.held(), reach.identity()) })
                .await;

            let _ = this.update(cx, |connection, cx| {
                connection.held = Held::Read(held.ok().flatten().map(|held| held.view));
                connection.identity = match identity {
                    Ok(identity) => Identity::Read(identity),
                    Err(problem) => Identity::Failed(problem),
                };
                cx.notify();
            });
        }));
    }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
    }

    /// The bucket answers a write and a delete before the wizard moves on; nothing is kept yet.
    pub fn probe(
        &mut self,
        input: BackupConnectionInput,
        module: Module,
        cx: &mut Context<Self>,
        proven: impl FnOnce(&mut App) + 'static,
    ) {
        if self.busy() {
            return;
        }

        let reach = self.reach.clone();

        self.probing = true;
        self.problem = None;
        cx.notify();

        self.working = Some(cx.spawn(async move |this, cx| {
            let answer = cx
                .background_executor()
                .spawn(async move {
                    let held = reach.held()?;
                    let deps = deps(&reach, held.as_ref());

                    probe_connection(&input, &module, &deps).map(drop)
                })
                .await;

            let ok = answer.is_ok();
            let _ = this.update(cx, |connection, cx| {
                connection.probing = false;
                connection.problem = answer.err();
                cx.notify();
            });

            if ok {
                cx.update(proven);
            }
        }));
    }

    /// Proven, then the identity settled, then kept: the secret key in the keychain, the rest beside it.
    pub fn save(
        &mut self,
        input: BackupConnectionInput,
        module: Module,
        cx: &mut Context<Self>,
        kept: impl FnOnce(&mut App) + 'static,
    ) {
        if self.busy() {
            return;
        }

        let reach = self.reach.clone();

        self.saving = true;
        self.problem = None;
        cx.notify();

        self.working = Some(cx.spawn(async move |this, cx| {
            let answer = cx
                .background_executor()
                .spawn(async move {
                    let held = reach.held()?;
                    let deps = deps(&reach, held.as_ref());
                    let (view, secret) = connect_backup(&input, &module, &deps)?;

                    reach.keeper.keep(&view, &secret).map_err(Problem::Kept)?;

                    Ok::<_, Problem>(view)
                })
                .await;

            let ok = answer.is_ok();
            let _ = this.update(cx, |connection, cx| {
                connection.saving = false;

                match answer {
                    Ok(view) => connection.held = Held::Read(Some(view)),
                    Err(problem) => connection.problem = Some(problem),
                }

                cx.notify();
            });

            if ok {
                cx.update(kept);
            }
        }));
    }

    pub fn forget(&mut self, cx: &mut Context<Self>) {
        if let Err(reason) = self.reach.keeper.forget() {
            self.problem = Some(Problem::Kept(reason));
        } else {
            self.held = Held::Read(None);
            self.problem = None;
        }

        cx.notify();
    }
}

fn deps<'a>(reach: &'a Reach, held: Option<&'a HeldBackup>) -> ConnectDeps<'a> {
    ConnectDeps {
        held,
        probe: reach.probe.as_ref(),
        console: reach.console.as_deref(),
        derive: &derive,
        random: &system_random,
    }
}
