use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_client::{AgentClient, Call, CallError};
use contract::Event;
use contract::schema::{
    BackupContentsResult, BackupDeclaration, BackupDeclarationCounts, BackupDeclarationLocation,
    BackupDeleteParams, BackupDeleteResult, BackupManifestTrigger, BackupPart,
    BackupRestoreDataResult, BackupRestoreSetupResult, BackupRunParams, BackupRunResult,
    BackupStatusResult, ModuleConfigResult,
};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::{App, Context, Entity, Subscription, Task};
use platform::PlatformBackup;
use serde_json::{Map, Value, json};

use crate::runtime::Runtime;
use crate::stores::load::Load;
use crate::stores::pending::{Gestures, Pending};
use crate::stores::snapshot::Snapshot;
use crate::views::backups::connection::BackupConnection;
use crate::views::backups::console::Console;
use crate::views::backups::problem::Problem;
use crate::views::backups::restore::{self, Phase, Restorer, Update, data_parts};
use crate::views::catalog::manifest::Module;
use crate::views::catalog::store::Catalog;
use crate::views::config::draft::{DraftState, ModuleDraft};
use crate::views::install::progress::{ModuleProgress, record, step_of};
use crate::views::install::store::{Install, InstallState};

/// A scheduled backup starts on its own, so the state is read again while the page is open.
pub const STATUS_POLL: Duration = Duration::from_secs(10);

pub const BACKUP_MODULE: &str = "core.backup";

const BACKUP_KIND: &str = "backup";
const DOCKER: &str = "runtime.docker";
const RESET: &str = "reset";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Overview,
    Frequency,
    Content,
    Destination,
}

impl Tab {
    pub const ALL: [Self; 4] = [
        Self::Overview,
        Self::Frequency,
        Self::Content,
        Self::Destination,
    ];
}

pub enum Listing {
    Loading,
    Ready(Vec<PlatformBackup>),
    Refused(Problem),
}

impl Listing {
    pub fn ready(&self) -> &[PlatformBackup] {
        match self {
            Self::Ready(backups) => backups,
            Self::Loading | Self::Refused(_) => &[],
        }
    }
}

pub enum Run {
    Idle,
    Running,
    Done(BackupRunResult),
    Failed(CallError),
}

pub enum Revert {
    Idle,
    Running {
        backup: String,
        phase: Phase,
    },
    Choosing {
        backup: String,
        extra: Vec<String>,
    },
    /// Refused before anything left this computer: wrong passphrase, console out of reach.
    Refused {
        backup: String,
        problem: Problem,
    },
    Failed {
        backup: String,
        phase: Phase,
        problem: Problem,
    },
    Done {
        backup: String,
        result: BackupRestoreDataResult,
    },
}

impl Revert {
    pub fn backup(&self) -> Option<&str> {
        match self {
            Self::Idle => None,
            Self::Running { backup, .. }
            | Self::Choosing { backup, .. }
            | Self::Refused { backup, .. }
            | Self::Failed { backup, .. }
            | Self::Done { backup, .. } => Some(backup),
        }
    }

    pub fn verifying(&self) -> bool {
        matches!(
            self,
            Self::Running {
                phase: Phase::Verify,
                ..
            }
        )
    }

    /// Past the passphrase: the revert goes on in its own dialog and nothing typed is kept.
    pub fn under_way(&self) -> bool {
        !matches!(self, Self::Idle | Self::Refused { .. }) && !self.verifying()
    }
}

pub fn step_events(sender: UnboundedSender<Event>) -> Call {
    Call::new().on_event(move |event| {
        let _ = sender.unbounded_send(event);
    })
}

/// One server's Backups page: what the agent and the console said, the configuration draft of `core.backup`,
/// and the gestures out.
pub struct BackupsPage {
    client: Arc<AgentClient>,
    console: Option<Arc<dyn Console>>,
    pub connection: Entity<BackupConnection>,
    pub server: String,
    pub tab: Tab,
    pub status: Load<BackupStatusResult>,
    pub list: Option<Listing>,
    pub contents: Load<BackupContentsResult>,
    pub draft: Entity<ModuleDraft>,
    pub run: Run,
    pub steps: Vec<ModuleProgress>,
    pub problem: Option<Problem>,
    pub naming: bool,
    pub asking: Option<PlatformBackup>,
    pub revert: Revert,
    pub restored: Option<BackupRestoreSetupResult>,
    pub save_first: bool,
    /// The extra services the reader keeps through a revert; every other one is uninstalled.
    pub unticked: BTreeSet<String>,
    /// The revert's own install run, beside the add flow's.
    pub installing: Entity<Install>,
    pub reset_problem: Option<Problem>,
    pub forget_on_reset: bool,
    /// The destination's connection form is open.
    pub editing: bool,
    /// Set while the setup's Turn on runs: whether a first backup follows once it is on.
    activating: Option<bool>,
    applying: bool,
    /// The draft reading and the connection last given to its answers.
    given: Option<(u64, bool)>,
    pending: Pending,
    run_task: Option<Task<()>>,
    events_task: Option<Task<()>>,
    status_task: Option<Task<()>>,
    list_task: Option<Task<()>>,
    contents_task: Option<Task<()>>,
    revert_task: Option<Task<()>>,
    poll: Option<Task<()>>,
    draft_observed: Subscription,
    _observed: [Subscription; 2],
}

impl Gestures for BackupsPage {
    fn pending(&mut self) -> &mut Pending {
        &mut self.pending
    }
}

impl BackupsPage {
    pub fn new(
        client: Arc<AgentClient>,
        console: Option<Arc<dyn Console>>,
        server: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let connection = BackupConnection::get(cx);
        let draft = ModuleDraft::open(&server, BACKUP_MODULE, true, cx);
        let installing = Install::on(Catalog::apart(cx), cx);
        let draft_observed = cx.observe(&draft, |page: &mut Self, _, cx| page.draft_moved(cx));
        let observed = [
            cx.observe(&connection, |page: &mut Self, _, cx| {
                page.connection_moved(cx)
            }),
            cx.observe(&installing, |page: &mut Self, _, cx| page.installed(cx)),
        ];

        let mut page = Self {
            client,
            list: console.as_ref().map(|_| Listing::Loading),
            console,
            connection,
            server,
            tab: Tab::Overview,
            status: Load::Loading,
            contents: Load::Loading,
            draft,
            run: Run::Idle,
            steps: Vec::new(),
            problem: None,
            naming: false,
            asking: None,
            revert: Revert::Idle,
            restored: None,
            save_first: true,
            unticked: BTreeSet::new(),
            installing,
            reset_problem: None,
            forget_on_reset: true,
            editing: false,
            activating: None,
            applying: false,
            given: None,
            pending: Pending::default(),
            run_task: None,
            events_task: None,
            status_task: None,
            list_task: None,
            contents_task: None,
            revert_task: None,
            poll: None,
            draft_observed,
            _observed: observed,
        };

        page.read(cx);
        page.connection
            .update(cx, |connection, cx| connection.read(cx));
        page
    }

    pub fn restorer(&self, cx: &App) -> Restorer {
        Restorer {
            client: self.client.clone(),
            reach: self.connection.read(cx).reach().clone(),
            executor: cx.background_executor().clone(),
        }
    }

    pub fn configured(&self) -> bool {
        self.status.ready().is_some_and(|status| status.configured)
    }

    pub fn setting_up(&self) -> bool {
        self.status.ready().is_some_and(|status| !status.configured)
    }

    pub fn manifest(&self, cx: &App) -> Option<Module> {
        let draft = self.draft.read(cx);

        if !matches!(draft.state, DraftState::Ready) {
            return None;
        }

        draft.answers().read(cx).module(BACKUP_MODULE).cloned()
    }

    pub fn name_of(&self, module: &str, cx: &App) -> String {
        self.draft.read(cx).answers().read(cx).name_of(module)
    }

    pub fn running(&self) -> bool {
        matches!(self.run, Run::Running)
    }

    /// Docker volumes stay out of backups; the page says so where Docker runs.
    pub fn docker(&self, cx: &App) -> bool {
        Snapshot::get(cx)
            .read(cx)
            .of(Some(&self.server))
            .is_some_and(|snapshot| snapshot.services.iter().any(|service| service.id == DOCKER))
    }

    pub fn removing(&self, id: &str) -> bool {
        self.pending.is(&remove_key(id))
    }

    pub fn resetting(&self) -> bool {
        self.pending.is(RESET)
    }

    pub fn applying(&self) -> bool {
        self.applying
    }

    pub fn busy(&self) -> bool {
        self.running()
            || self.pending.any()
            || matches!(
                self.revert,
                Revert::Running { .. } | Revert::Choosing { .. }
            )
    }

    pub fn listed(&self) -> &[PlatformBackup] {
        self.list.as_ref().map_or(&[], Listing::ready)
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.read_status(false, cx);
        self.read_list(cx);
        self.read_contents(cx);
    }

    pub fn show(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        cx.notify();
    }

    pub fn ask_name(&mut self, naming: bool, cx: &mut Context<Self>) {
        self.naming = naming;
        cx.notify();
    }

    /// The steps arrive while the run goes on; the answer closes it, then the state and the list are read again.
    pub fn run_now(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if self.running() {
            return;
        }

        self.naming = false;
        self.tab = Tab::Overview;
        self.revert = Revert::Idle;
        self.run = Run::Running;
        self.steps.clear();
        cx.notify();

        let client = self.client.clone();
        let server = self.server.clone();
        let (sender, events) = unbounded::<Event>();
        let params = BackupRunParams {
            databases: None,
            name: name.clone(),
            projects: None,
        };

        let call = async move {
            client
                .call::<BackupRunResult>(&server, "backup.run", params, step_events(sender))
                .await
        };

        self.follow_steps(events, cx);
        self.run_task = Some(cx.spawn(async move |this, cx| {
            let answer = call.await;

            let _ = this.update(cx, |page, cx| {
                if let Ok(result) = &answer {
                    page.declare(result, name, cx);
                }

                page.run = match answer {
                    Ok(result) => Run::Done(result),
                    Err(error) => Run::Failed(error),
                };
                page.read(cx);
            });
        }));
    }

    fn follow_steps(&mut self, mut events: UnboundedReceiver<Event>, cx: &mut Context<Self>) {
        self.events_task = Some(cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                let _ = this.update(cx, |page, cx| page.note(&event, cx));
            }
        }));
    }

    /// A console held in memory hears of the run as the agent would tell it; the real one heard from the agent.
    fn declare(&self, result: &BackupRunResult, name: Option<String>, cx: &App) {
        let (Some(console), Some(view)) = (&self.console, self.connection.read(cx).view()) else {
            return;
        };
        let counted = |kind: fn(&BackupPart) -> bool| {
            result.parts.iter().filter(|part| kind(part)).count() as u64
        };
        let storage = &view.storage;
        let declaration = BackupDeclaration {
            id: result.id.clone(),
            created_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            trigger: BackupManifestTrigger::Manual,
            name,
            bytes: result.bytes,
            counts: BackupDeclarationCounts {
                setup: true,
                home: counted(|part| matches!(part, BackupPart::Home(_))) > 0,
                databases: counted(|part| matches!(part, BackupPart::Database(_))),
                projects: counted(|part| matches!(part, BackupPart::Project(_))),
                paths: counted(|part| matches!(part, BackupPart::Path(_))),
            },
            config_revision: 0,
            agent_version: String::new(),
            recipient: view.recipient.clone(),
            kdf_salt: view.kdf_salt.clone(),
            location: BackupDeclarationLocation {
                endpoint: storage.endpoint.clone(),
                region: storage.region.clone(),
                bucket: storage.bucket.clone(),
                key: format!("{}/manifest.json", result.key),
                path_style: storage.path_style,
                sha256: "0".repeat(64),
            },
        };
        let server_name = Runtime::server(cx, &self.server)
            .map(|server| server.name)
            .unwrap_or_default();

        console.declared(PlatformBackup {
            declaration,
            server_id: Some(self.server.clone()),
            server_name,
        });
    }

    pub fn dismiss_run(&mut self, cx: &mut Context<Self>) {
        self.run = Run::Idle;
        self.steps.clear();
        cx.notify();
    }

    pub fn remove(&mut self, id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let server = self.server.clone();
        let params = BackupDeleteParams { id: id.clone() };

        self.problem = None;

        let work = async move {
            client
                .call::<BackupDeleteResult>(&server, "backup.delete", params, Call::new())
                .await
        };

        self.gesture(remove_key(&id), cx, work, move |page, answer, cx| {
            match answer {
                Ok(_) => {
                    if let Some(console) = &page.console {
                        console.forgotten(&id);
                    }
                }
                Err(error) => page.problem = Some(Problem::Call(error)),
            }

            page.read_list(cx);
        });
    }

    /// A missed beat keeps what was read rather than flickering to a refusal.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.read_status(true, cx);
    }

    fn read_status(&mut self, quiet: bool, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let server = self.server.clone();
        let was_running = self.status.ready().is_some_and(|status| status.running);

        if !quiet && self.status.refusal().is_some() {
            self.status = Load::Loading;
        }

        self.status_task = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .call::<BackupStatusResult>(&server, "backup.status", (), Call::new().polled())
                .await;

            let _ = this.update(cx, |page, cx| {
                let held = page.status.ready().is_some();

                match answer {
                    Err(_) if quiet && held => return,
                    Ok(status) => {
                        let ended = was_running && !status.running;

                        page.status = Load::Ready(status);

                        if ended {
                            page.read_list(cx);
                        }
                    }
                    Err(error) => page.status = Load::Refused(error),
                }

                page.follow_status(cx);
                cx.notify();
            });
        }));
    }

    pub fn read_list(&mut self, cx: &mut Context<Self>) {
        if self.console.is_none() {
            return;
        }

        if matches!(self.list, Some(Listing::Refused(_))) {
            self.list = Some(Listing::Loading);
        }

        let restorer = self.restorer(cx);
        let server = self.server.clone();

        self.list_task = Some(cx.spawn(async move |this, cx| {
            let answer = restorer.server_backups(&server).await;

            let _ = this.update(cx, |page, cx| {
                page.list = Some(match answer {
                    Ok(backups) => Listing::Ready(backups),
                    Err(problem) => Listing::Refused(problem),
                });
                cx.notify();
            });
        }));
    }

    pub fn read_contents(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let server = self.server.clone();

        self.contents_task = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .call::<BackupContentsResult>(&server, "backup.contents", json!({}), Call::new())
                .await;

            let _ = this.update(cx, |page, cx| {
                // A refused reread keeps the list already ticked.
                if answer.is_ok() || page.contents.ready().is_none() {
                    page.contents = Load::from_answer(answer);
                }

                cx.notify();
            });
        }));
    }

    fn follow_status(&mut self, cx: &mut Context<Self>) {
        if !self.configured() {
            self.poll = None;
            return;
        }

        if self.poll.is_some() {
            return;
        }

        self.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STATUS_POLL).await;

                if this.update(cx, |page, cx| page.refresh(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    pub(super) fn note(&mut self, event: &Event, cx: &mut Context<Self>) {
        if let Some((module, entry)) = step_of(event, Instant::now()) {
            record(&mut self.steps, &module, entry);
            cx.notify();
        }
    }

    /// The draft's run ending re-reads the state; the setup's own run then turns to the overview.
    fn draft_moved(&mut self, cx: &mut Context<Self>) {
        let applying = self.draft.read(cx).applying(cx);
        let ended = self.applying && !applying;

        self.applying = applying;
        self.give_connected(cx);

        if !ended {
            return;
        }

        let applied = matches!(
            &self.draft.read(cx).run().read(cx).state,
            InstallState::Done { result, .. } if result.failed.is_empty()
        );
        let run_first = self.activating.take();

        if !applied {
            cx.notify();
            return;
        }

        self.tab = Tab::Overview;
        self.read(cx);

        if run_first == Some(true) {
            self.run_now(None, cx);
        }
    }

    fn connection_moved(&mut self, cx: &mut Context<Self>) {
        self.give_connected(cx);
        cx.notify();
    }

    /// The bucket's fields are this computer's connection: weighed as given once it is held.
    fn give_connected(&mut self, cx: &mut Context<Self>) {
        let held = self.connection.read(cx).view().is_some();
        let draft = self.draft.read(cx);
        let given = (draft.revision(), held);

        if !matches!(draft.state, DraftState::Ready) || self.given == Some(given) {
            return;
        }

        let kinds: BTreeSet<String> = held.then(|| BACKUP_KIND.to_owned()).into_iter().collect();
        let answers = draft.answers().clone();

        self.given = Some(given);
        cx.defer(move |cx| {
            answers.update(cx, |answers, cx| answers.set_connected(kinds, cx));
        });
    }

    /// The setup's last step: the configuration applied, then the overview, and a first backup when asked.
    pub fn activate(&mut self, run_first: bool, cx: &mut Context<Self>) {
        self.activating = Some(run_first);
        self.apply_held(cx);

        if !self.applying {
            self.activating = None;
        }
    }

    /// This computer's connection applied to the server, with whatever else the draft holds.
    pub fn apply_held(&mut self, cx: &mut Context<Self>) {
        self.put_connection(cx);
        self.draft.update(cx, |draft, cx| draft.reconfigure(cx));
        self.applying = self.draft.read(cx).applying(cx);
        cx.notify();
    }

    /// The fields the connection fills; its secret key rides the install's secrets line, never the configuration.
    fn put_connection(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.connection.read(cx).view().cloned() else {
            return;
        };
        let storage = view.storage;
        let values = [
            ("endpoint", Value::from(storage.endpoint)),
            ("region", storage.region.into()),
            ("bucket", storage.bucket.into()),
            ("prefix", storage.prefix.into()),
            ("path_style", storage.path_style.into()),
            ("access_key_id", storage.access_key_id.into()),
            ("recipient", view.recipient.into()),
            ("kdf_salt", view.kdf_salt.into()),
        ];

        self.draft.update(cx, |draft, cx| {
            for (key, value) in values {
                draft.set_value(key, value, cx);
            }
        });
    }

    /// Uninstalls `core.backup`; the backups made stay in the bucket and in the list.
    pub fn reset(&mut self, forget_connection: bool, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let server = self.server.clone();
        let (sender, events) = unbounded::<Event>();

        self.run = Run::Idle;
        self.steps.clear();
        self.reset_problem = None;
        self.follow_steps(events, cx);

        let work = async move {
            client
                .request(
                    &server,
                    "uninstall",
                    Some(json!({ "modules": [BACKUP_MODULE] })),
                    step_events(sender),
                )
                .await
        };

        self.gesture(RESET, cx, work, move |page, answer, cx| match answer {
            Err(error) => page.reset_problem = Some(Problem::Call(error)),
            Ok(_) => {
                if forget_connection {
                    page.connection
                        .update(cx, |connection, cx| connection.forget(cx));
                }

                page.tab = Tab::Overview;
                page.steps.clear();
                page.given = None;
                page.draft = ModuleDraft::open(&page.server, BACKUP_MODULE, true, cx);
                page.draft_observed =
                    cx.observe(&page.draft, |page: &mut Self, _, cx| page.draft_moved(cx));
                page.read(cx);
            }
        });
    }

    pub fn ask_revert(&mut self, backup: Option<PlatformBackup>, cx: &mut Context<Self>) {
        let closing = backup.is_none();

        self.asking = backup;

        if closing && !self.revert.under_way() {
            self.dismiss_revert(cx);
        }

        cx.notify();
    }

    fn phase(&mut self, backup: &str, phase: Phase, cx: &mut Context<Self>) {
        self.revert = Revert::Running {
            backup: backup.to_owned(),
            phase,
        };
        cx.notify();
    }

    fn fail(&mut self, backup: &str, phase: Phase, problem: Problem, cx: &mut Context<Self>) {
        self.revert = Revert::Failed {
            backup: backup.to_owned(),
            phase,
            problem,
        };
        cx.notify();
    }

    /// The passphrase checked here, the current state saved when asked, then the backup's configuration, its
    /// services, the choice of extra services, and its data.
    pub fn revert_to(&mut self, passphrase: String, save_first: bool, cx: &mut Context<Self>) {
        let Some(backup) = self
            .asking
            .as_ref()
            .map(|backup| backup.declaration.id.clone())
        else {
            return;
        };

        self.run = Run::Idle;
        self.restored = None;
        self.save_first = save_first;
        self.unticked.clear();
        self.steps.clear();
        self.phase(&backup, Phase::Verify, cx);

        let restorer = self.restorer(cx);
        let server = self.server.clone();
        let (updates, mut heard) = unbounded::<Update>();

        self.revert_task = Some(cx.spawn(async move |this, cx| {
            let setup = restorer.setup(&server, &backup, passphrase, true, save_first, updates);
            let listen = async {
                while let Some(update) = heard.next().await {
                    let _ = this.update(cx, |page, cx| match update {
                        Update::Phase(phase) => {
                            let backup = page.revert.backup().unwrap_or_default().to_owned();

                            page.phase(&backup, phase, cx);
                        }
                        Update::Event(event) => page.note(&event, cx),
                    });
                }
            };
            let (answer, ()) = futures::join!(setup, listen);

            let _ = this.update(cx, |page, cx| page.after_setup(&backup, answer, cx));
        }));
    }

    fn after_setup(
        &mut self,
        backup: &str,
        answer: Result<(BackupRestoreSetupResult, restore::Unlocked), Problem>,
        cx: &mut Context<Self>,
    ) {
        let reached = match &self.revert {
            Revert::Running { phase, .. } => *phase,
            _ => Phase::Verify,
        };

        let (setup, unlocked) = match answer {
            Ok(done) => done,
            Err(problem) if reached == Phase::Verify => {
                self.revert = Revert::Refused {
                    backup: backup.to_owned(),
                    problem,
                };
                cx.notify();
                return;
            }
            Err(problem) => return self.fail(backup, reached, problem, cx),
        };

        restore::remember(&self.server, unlocked, cx);
        self.asking = None;
        self.tab = Tab::Overview;
        self.restored = Some(setup.clone());
        self.phase(backup, Phase::Install, cx);
        self.install_restored(backup.to_owned(), setup, cx);
    }

    /// `module.config` hands each restored module its values, as the backup's configuration recorded them.
    fn install_restored(
        &mut self,
        backup: String,
        setup: BackupRestoreSetupResult,
        cx: &mut Context<Self>,
    ) {
        let client = self.client.clone();
        let server = self.server.clone();
        let asked: Vec<String> = setup
            .modules
            .iter()
            .filter(|id| !setup.defer.contains(id))
            .cloned()
            .collect();

        self.revert_task = Some(cx.spawn(async move |this, cx| {
            let mut config = Map::new();

            for id in &asked {
                let answer = client
                    .call::<ModuleConfigResult>(
                        &server,
                        "module.config",
                        json!({ "id": id }),
                        Call::new(),
                    )
                    .await;

                match answer {
                    Ok(result) => {
                        config.insert(
                            id.clone(),
                            Value::Object(result.values.into_iter().collect()),
                        );
                    }
                    Err(error) => {
                        let _ = this.update(cx, |page, cx| {
                            page.fail(&backup, Phase::Install, Problem::Call(error), cx);
                        });
                        return;
                    }
                }
            }

            let _ = this.update(cx, |page, cx| {
                page.installing.update(cx, |run, cx| {
                    run.reset(cx);
                    run.start(&server, setup.modules, config, setup.defer, cx);
                });
            });
        }));
    }

    /// The revert's install ended: its verdict decides whether the data follows.
    fn installed(&mut self, cx: &mut Context<Self>) {
        let Revert::Running {
            backup,
            phase: Phase::Install,
        } = &self.revert
        else {
            return;
        };
        let run = self.installing.read(cx);

        if run.working() || matches!(run.state, InstallState::Idle) {
            return;
        }

        let backup = backup.clone();
        let refused = match &run.state {
            InstallState::Failed { error, .. } => Some(Problem::Call(error.clone())),
            InstallState::Done { result, .. } if !result.failed.is_empty() => {
                Some(Problem::InstallFailed(result.failed.clone()))
            }
            _ => None,
        };

        if let Some(problem) = refused {
            return self.fail(&backup, Phase::Install, problem, cx);
        }

        let extra = self
            .restored
            .as_ref()
            .map(|setup| setup.extra.clone())
            .unwrap_or_default();

        if extra.is_empty() {
            self.restore_data(backup, cx);
        } else {
            self.revert = Revert::Choosing { backup, extra };
            cx.notify();
        }
    }

    /// The ticked extra services go, then the data comes back.
    pub fn settle_extra(&mut self, uninstall: Vec<String>, cx: &mut Context<Self>) {
        let Revert::Choosing { backup, .. } = &self.revert else {
            return;
        };
        let backup = backup.clone();

        if uninstall.is_empty() {
            return self.restore_data(backup, cx);
        }

        self.phase(&backup, Phase::Extra, cx);
        self.steps.clear();

        let client = self.client.clone();
        let server = self.server.clone();
        let (sender, events) = unbounded::<Event>();

        self.follow_steps(events, cx);
        self.revert_task = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .request(
                    &server,
                    "uninstall",
                    Some(json!({ "modules": uninstall })),
                    step_events(sender),
                )
                .await;

            let _ = this.update(cx, |page, cx| match answer {
                Ok(_) => page.restore_data(backup, cx),
                Err(error) => page.fail(&backup, Phase::Extra, Problem::Call(error), cx),
            });
        }));
    }

    fn restore_data(&mut self, backup: String, cx: &mut Context<Self>) {
        let parts = self
            .restored
            .as_ref()
            .map(|setup| data_parts(&setup.parts))
            .unwrap_or_default();

        self.phase(&backup, Phase::Data, cx);
        self.steps.clear();

        if parts.is_empty() {
            restore::forget(&self.server, cx);
            self.revert = Revert::Done {
                backup,
                result: BackupRestoreDataResult {
                    restored: Vec::new(),
                    failed: Vec::new(),
                    started: Vec::new(),
                    warnings: Vec::new(),
                },
            };
            self.read(cx);
            return;
        }

        let Some(unlocked) = restore::recall(&self.server, cx) else {
            return self.fail(&backup, Phase::Data, Problem::PassphraseNeeded, cx);
        };
        let restorer = self.restorer(cx);
        let server = self.server.clone();
        let (updates, mut heard) = unbounded::<Update>();

        self.revert_task = Some(cx.spawn(async move |this, cx| {
            let data = restorer.data(&server, parts, unlocked, updates);
            let listen = async {
                while let Some(update) = heard.next().await {
                    if let Update::Event(event) = update {
                        let _ = this.update(cx, |page, cx| page.note(&event, cx));
                    }
                }
            };
            let (answer, ()) = futures::join!(data, listen);

            let _ = this.update(cx, |page, cx| {
                match answer {
                    Ok(result) => {
                        restore::forget(&page.server, cx);
                        page.revert = Revert::Done { backup, result };
                    }
                    Err(problem) => page.fail(&backup, Phase::Data, problem, cx),
                }

                page.read(cx);
            });
        }));
    }

    pub fn dismiss_revert(&mut self, cx: &mut Context<Self>) {
        self.revert = Revert::Idle;
        self.restored = None;
        self.steps.clear();
        cx.notify();
    }

    /// The phases this revert goes through, as its dialog lists them.
    pub fn phases(&self) -> Vec<Phase> {
        let extra = self
            .restored
            .as_ref()
            .is_some_and(|setup| !setup.extra.is_empty());

        Phase::ALL
            .into_iter()
            .filter(|phase| match phase {
                Phase::Verify => false,
                Phase::Save => self.save_first,
                Phase::Extra => extra,
                _ => true,
            })
            .collect()
    }
}

fn remove_key(id: &str) -> String {
    format!("remove:{id}")
}
