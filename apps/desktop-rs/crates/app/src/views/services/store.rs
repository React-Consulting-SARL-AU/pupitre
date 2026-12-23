mod databases;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use agent_client::{Call, CallError};
use contract::ServiceState;
use contract::schema::{
    AgentPairParams, AgentPairParamsKind, AgentPairResult, DbDumpParams, DbDumpResult,
    DbImportParams, DbImportResult, DbListResultDatabasesItem, DbShellResult, DbUrlParamsEngine,
    DbUrlResult, FsListResult, FsListResultEntriesItem, FsRemoveParams, FsRemoveResult,
    FsStatResultKind, ModuleConfigParams, ServiceRestartResult, ServiceStopResultLogin,
    TunnelStatusResult, UninstallParams, UninstallResult,
};
use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, Global, PathPromptOptions, Subscription,
};
use serde_json::json;
use terminal::run::{TabKind, TerminalCommand, completions, work_root};

use crate::i18n::t;
use crate::runtime::Runtime;
use crate::stores::account::device_name;
use crate::stores::load::Load;
use crate::stores::navigation::{Navigation, View};
use crate::stores::pending::{Gestures, Pending};
use crate::stores::servers::{Servers, Switched};
use crate::stores::snapshot::Snapshot;
use crate::views::catalog::store::Catalog;
use crate::views::config::draft::ModuleDraft;
use crate::views::config::module_config::ModuleConfig;
use crate::views::files::paths::within;
use crate::views::forwards::store::{Forwards, Opening, Refused};
use crate::views::install::managed::BACKUP_MODULE;
use crate::views::project::dns::{publish, records};
use crate::views::services::pairing::{PAIR_COMMAND, PairingProblem, pairing_label, pairing_link};
use crate::views::services::tabs::ServiceTab;
use crate::views::terminals::Terminals;
use crate::views::transfers;
use crate::views::transfers::queue::Transfers;
use data::transfers::Status;

#[cfg(test)]
pub use databases::database_of_export;
pub use databases::{Doing, exportable};

/// A service's page as the screen holds it: credential labels only, their values never leave the answer.
#[derive(Clone, Debug, PartialEq)]
pub struct ServiceDetail {
    pub id: String,
    pub name: String,
    pub state: ServiceState,
    /// False for a module put on the machine with its questions left unanswered.
    pub configured: bool,
    pub version: Option<String>,
    pub port: Option<u16>,
    pub unit: Option<String>,
    pub credentials: Vec<String>,
    pub login: Option<ServiceStopResultLogin>,
}

impl From<ServiceRestartResult> for ServiceDetail {
    fn from(answer: ServiceRestartResult) -> Self {
        Self {
            login: answer.login,
            id: answer.id,
            name: answer.name,
            state: answer.state,
            configured: answer.configured != Some(false),
            version: answer.version,
            port: answer.port,
            unit: answer.unit,
            credentials: answer
                .credentials
                .map(|held| held.into_keys().collect())
                .unwrap_or_default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Start,
    Stop,
    Restart,
}

impl Control {
    pub fn command(self) -> &'static str {
        match self {
            Self::Start => "service.start",
            Self::Stop => "service.stop",
            Self::Restart => "service.restart",
        }
    }
}

/// The row the database's connection URL shows in, among the credentials (Electron's `CONNECTION_LABEL`).
pub const CONNECTION_LABEL: &str = "connection-url";
const COPIED_MS: u64 = 1600;
const EXPOSURE_PREFIX: &str = "exposure.";

/// A removal from its confirmation to the server's answer.
#[derive(Debug)]
pub enum Removal {
    Idle,
    Running,
    Done { failed: Vec<String> },
    Failed(CallError),
}

/// Electron's `services` store: the open service, its controls, credentials, removal, and the add flow's switch.
pub struct ServicesStore {
    open: Option<String>,
    tab: ServiceTab,
    detail: Load<ServiceDetail>,
    adding: bool,
    problem: Option<CallError>,
    /// A value shown on the reader's demand, forgotten when hidden or when the page closes.
    revealed: BTreeMap<String, String>,
    copied: Option<String>,
    removal: Removal,
    forward_refused: Option<Refused>,
    pairing: Option<PairingProblem>,
    /// Read with an exposure module's page, for the routes it serves.
    tunnel: Option<TunnelStatusResult>,
    tunnel_problem: Option<CallError>,
    /// The open service's settings draft and the form drawn on it.
    configuring: Option<(Entity<ModuleDraft>, Entity<ModuleConfig>)>,
    /// What the last export or import of a database engine came to.
    pub database: Option<DatabaseOutcome>,
    /// `None` until the tab opens on an engine that runs and an agent that lists them.
    databases: Option<Load<Vec<DbListResultDatabasesItem>>>,
    /// Something changed while the list was being read: it is read once more.
    databases_moved: bool,
    exported: BTreeMap<String, String>,
    /// The database whose deletion waits for the reader's word.
    deleting: Option<DbListResultDatabasesItem>,
    /// The agent runs one database gesture at a time and calls a second one busy: they wait here instead.
    turns: Arc<futures::lock::Mutex<()>>,
    /// `None` until asked: listing the folder is the reader's gesture.
    pub dumps: Option<Load<Vec<FsListResultEntriesItem>>>,
    /// Dumps sent from this computer, imported once their upload lands.
    pub imports: Vec<PendingImport>,
    uploads: Option<Subscription>,
    /// Numbers each database shell's tmux session in this run.
    shells: usize,
    pending: Pending,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PendingImport {
    pub transfer: String,
    pub server: String,
    pub module: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DatabaseOutcome {
    Dump { path: String, bytes: u64 },
    Import { imported: Vec<String> },
}

/// The folder under the server's projects root where dumps are dropped and written.
pub const DUMPS_DIR: &str = "dumps";

/// The engine a `db.<engine>` module answers for; any other module has no database gestures.
pub fn engine_of(module: &str) -> Option<DbUrlParamsEngine> {
    match module.strip_prefix("db.")? {
        "mysql" => Some(DbUrlParamsEngine::Mysql),
        "postgres" => Some(DbUrlParamsEngine::Postgres),
        "mongodb" => Some(DbUrlParamsEngine::Mongodb),
        _ => None,
    }
}

/// The agent's client command in its own tmux session, quoted for the remote shell; a second line would be a
/// second command, so it is refused.
pub fn database_shell(session: &str, command: &str) -> Option<TerminalCommand> {
    if command.is_empty() || command.contains(['\r', '\n', '\0']) {
        return None;
    }

    let quoted = format!("'{}'", command.replace('\'', "'\\''"));

    Some(TerminalCommand {
        kind: TabKind::Shell,
        tmux: ["new-session", "-A", "-s", session, &quoted].join(" "),
        session: session.to_owned(),
    })
}

/// As the agent parses it: `db.import` takes the database's name, never the file's.
pub fn database_of_dump(file: &str) -> String {
    let named = ["fulldump_", "dump_"]
        .iter()
        .find_map(|prefix| file.strip_prefix(prefix))
        .and_then(|rest| {
            let (base, _) = rest.split_once('.')?;
            let (name, stamp) = base.rsplit_once('_')?;

            (!name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !stamp.is_empty()
                && stamp.chars().all(|c| c.is_ascii_digit()))
            .then(|| name.to_owned())
        });

    named.unwrap_or_else(|| file.split('.').next().unwrap_or(file).to_owned())
}

struct Held(Entity<ServicesStore>);

impl Global for Held {}

impl Gestures for ServicesStore {
    fn pending(&mut self) -> &mut Pending {
        &mut self.pending
    }
}

impl ServicesStore {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let servers = Servers::get(cx);
        let navigation = Navigation::get(cx);
        let store = cx.new(|cx| {
            cx.observe(&navigation, |store: &mut Self, navigation, cx| {
                if store.adding && navigation.read(cx).view() != View::Services {
                    store.adding = false;
                    cx.notify();
                }
            })
            .detach();
            cx.subscribe(&servers, |store: &mut Self, _, _: &Switched, cx| {
                store.close();
                store.adding = false;
                cx.notify();
            })
            .detach();

            Self {
                open: None,
                tab: ServiceTab::Overview,
                detail: Load::Loading,
                adding: false,
                problem: None,
                revealed: BTreeMap::new(),
                copied: None,
                removal: Removal::Idle,
                forward_refused: None,
                pairing: None,
                tunnel: None,
                tunnel_problem: None,
                configuring: None,
                database: None,
                databases: None,
                databases_moved: false,
                exported: BTreeMap::new(),
                deleting: None,
                turns: Arc::default(),
                dumps: None,
                imports: Vec::new(),
                uploads: None,
                shells: 0,
                pending: Pending::default(),
            }
        });

        cx.set_global(Held(store.clone()));
        store
    }

    pub fn detail(&self) -> &Load<ServiceDetail> {
        &self.detail
    }

    pub fn adding(&self) -> bool {
        self.adding
    }

    pub fn problem(&self) -> Option<&CallError> {
        self.problem.as_ref()
    }

    pub fn is_pending(&self, control: Control) -> bool {
        self.pending.is(control.command())
    }

    pub fn controlling(&self) -> bool {
        [Control::Start, Control::Stop, Control::Restart]
            .into_iter()
            .any(|control| self.is_pending(control))
    }

    pub fn revealed(&self, label: &str) -> Option<&str> {
        self.revealed.get(label).map(String::as_str)
    }

    pub fn copied(&self, label: &str) -> bool {
        self.copied.as_deref() == Some(label)
    }

    pub fn is_asking(&self, label: &str) -> bool {
        self.pending.is(&format!("credential:{label}"))
    }

    pub fn removal(&self) -> &Removal {
        &self.removal
    }

    /// What the last gestures left on the page, which a new reading makes stale; what was read stays shown.
    fn forget_outcomes(&mut self) {
        self.problem = None;
        self.revealed.clear();
        self.copied = None;
        self.removal = Removal::Idle;
        self.forward_refused = None;
        self.pairing = None;
        self.tunnel_problem = None;
        self.database = None;
    }

    fn close(&mut self) {
        self.forget_outcomes();
        self.open = None;
        self.detail = Load::Loading;
        self.tunnel = None;
        self.configuring = None;
        self.databases = None;
        self.exported.clear();
        self.deleting = None;
        self.dumps = None;
        self.imports.clear();
    }

    pub fn hide(&mut self, label: &str, cx: &mut Context<Self>) {
        self.revealed.remove(label);
        cx.notify();
    }

    /// Read again at each gesture: a value is never kept between two, only shown while the reader asks.
    pub fn reveal(&mut self, label: &str, copy: bool, cx: &mut Context<Self>) {
        let (Some(server), Some(module)) = (active(cx), self.open.clone()) else {
            return;
        };
        let client = Runtime::client(cx);
        let wanted = label.to_owned();
        let work = async move {
            if wanted == CONNECTION_LABEL {
                return client
                    .call::<DbUrlResult>(
                        &server,
                        "db.url",
                        ModuleConfigParams { id: module },
                        Call::new(),
                    )
                    .await
                    .map(|answer| Some(answer.url));
            }

            client
                .call::<ServiceRestartResult>(
                    &server,
                    "service.status",
                    ModuleConfigParams { id: module },
                    Call::new(),
                )
                .await
                .map(|answer| answer.credentials.and_then(|mut held| held.remove(&wanted)))
        };
        let label = label.to_owned();

        self.problem = None;
        self.gesture(
            format!("credential:{label}"),
            cx,
            work,
            move |store, answer, cx| {
                match answer {
                    Ok(Some(value)) if copy => {
                        cx.write_to_clipboard(ClipboardItem::new_string(value));
                        store.copied = Some(label.clone());
                        store.forget_copied(cx);
                    }
                    Ok(Some(value)) => {
                        store.revealed.insert(label.clone(), value);
                    }
                    Ok(None) => {}
                    Err(error) => store.problem = Some(error),
                }

                if label == CONNECTION_LABEL
                    && let Load::Ready(detail) = &mut store.detail
                    && !detail
                        .credentials
                        .iter()
                        .any(|held| held == CONNECTION_LABEL)
                {
                    detail.credentials.push(CONNECTION_LABEL.to_owned());
                }
            },
        );
    }

    fn forget_copied(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(COPIED_MS))
                .await;

            let _ = this.update(cx, |store, cx| {
                store.copied = None;
                cx.notify();
            });
        })
        .detach();
    }

    /// The agent's `uninstall` of this one service; the page then says what came of it.
    pub fn remove(&mut self, cx: &mut Context<Self>) {
        let (Some(server), Some(module)) = (active(cx), self.open.clone()) else {
            return;
        };
        let client = Runtime::client(cx);
        let params = UninstallParams {
            modules: vec![module],
        };
        let work = async move {
            client
                .call::<UninstallResult>(&server, "uninstall", params, Call::new())
                .await
        };

        self.removal = Removal::Running;
        self.gesture("uninstall", cx, work, |store, answer, cx| {
            store.removal = match answer {
                Ok(answer) => Removal::Done {
                    failed: answer.failed,
                },
                Err(error) => Removal::Failed(error),
            };

            Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
        });
    }

    pub fn set_adding(&mut self, adding: bool, cx: &mut Context<Self>) {
        self.adding = adding;
        cx.notify();
    }

    /// Read once when the page opens on a module, and again on Refresh.
    pub fn show(&mut self, module: &str, cx: &mut Context<Self>) {
        if self.open.as_deref() != Some(module) {
            self.tab = ServiceTab::Overview;
            self.read(module, cx);
        }
    }

    pub fn tab(&self) -> ServiceTab {
        self.tab
    }

    pub fn set_tab(&mut self, tab: ServiceTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.follow_databases(cx);
        cx.notify();
    }

    /// Whether the page on screen is being read, for the first time or again.
    pub fn is_reading(&self, cx: &App) -> bool {
        active(cx)
            .zip(self.open.as_deref())
            .is_some_and(|(server, module)| self.pending.is(&reading(&server, module)))
    }

    pub fn read(&mut self, module: &str, cx: &mut Context<Self>) {
        let Some(server) = active(cx) else {
            return;
        };

        load_catalog(&server, cx);

        let client = Runtime::client(cx);
        let params = ModuleConfigParams {
            id: module.to_owned(),
        };
        let target = server.clone();
        let work = async move {
            client
                .call::<ServiceRestartResult>(&target, "service.status", params, Call::new())
                .await
        };

        if self.open.as_deref() == Some(module) && self.detail.ready().is_some() {
            self.forget_outcomes();
        } else {
            self.close();
        }

        let (asked, on) = (module.to_owned(), server.clone());

        self.open = Some(module.to_owned());
        self.gesture(
            reading(&server, module),
            cx,
            work,
            move |store, answer, cx| {
                if store.open.as_deref() != Some(&asked) || active(cx).as_deref() != Some(&on) {
                    return;
                }

                store.detail = Load::from_answer(answer.map(ServiceDetail::from));
                store.configure(cx);
                store.follow_databases(cx);
            },
        );

        if module.starts_with(EXPOSURE_PREFIX) {
            self.read_tunnel(cx);
        }
    }

    /// The service's own settings, read once its page answered; the backups keep theirs on their own page.
    fn configure(&mut self, cx: &mut Context<Self>) {
        let (Some(server), Some(module), Load::Ready(detail)) =
            (active(cx), self.open.clone(), &self.detail)
        else {
            return;
        };

        if module == BACKUP_MODULE {
            return;
        }

        let draft = ModuleDraft::open(&server, &module, detail.configured, cx);
        let form = cx.new(|cx| ModuleConfig::new(draft.clone(), None, cx));

        self.configuring = Some((draft, form));
    }

    pub fn configuring(&self) -> Option<&(Entity<ModuleDraft>, Entity<ModuleConfig>)> {
        self.configuring.as_ref()
    }

    fn read_tunnel(&mut self, cx: &mut Context<Self>) {
        let Some(server) = active(cx) else {
            return;
        };
        let client = Runtime::client(cx);
        let work = async move {
            client
                .call::<TunnelStatusResult>(&server, "tunnel.status", json!({}), Call::new())
                .await
        };

        self.gesture("tunnel.status", cx, work, |store, answer, _| match answer {
            Ok(tunnel) => store.tunnel = Some(tunnel),
            Err(error) => store.tunnel_problem = Some(error),
        });
    }

    pub fn exposure(&self) -> Option<&TunnelStatusResult> {
        exposure_of(self.open.as_deref(), self.tunnel.as_ref())
    }

    pub fn tunnel_problem(&self) -> Option<&CallError> {
        self.tunnel_problem.as_ref()
    }

    pub fn syncing(&self) -> bool {
        self.pending.is("tunnel.sync")
    }

    /// Electron's `tunnel.sync`: the agent rewrites its routes, then the app writes their Cloudflare records.
    pub fn sync_routes(&mut self, cx: &mut Context<Self>) {
        let Some(server) = active(cx) else {
            return;
        };
        let client = Runtime::client(cx);
        let records = records(cx);
        let strings = t(cx);
        let async_cx = cx.to_async();
        let work = async move {
            let written =
                publish(client.clone(), server.clone(), records, strings, &async_cx).await;
            let read = client
                .call::<TunnelStatusResult>(&server, "tunnel.status", json!({}), Call::new())
                .await;

            (written, read)
        };

        self.tunnel_problem = None;
        self.gesture("tunnel.sync", cx, work, |store, (written, read), _| {
            match read {
                Ok(tunnel) => store.tunnel = Some(tunnel),
                Err(error) => store.tunnel_problem = Some(error),
            }

            if let Err(error) = written {
                store.tunnel_problem = Some(error);
            }
        });
    }

    pub fn control(&mut self, control: Control, cx: &mut Context<Self>) {
        let (Some(server), Some(module)) = (active(cx), self.open.clone()) else {
            return;
        };

        if self.controlling() {
            return;
        }

        let client = Runtime::client(cx);
        let params = ModuleConfigParams { id: module };
        let work = async move {
            client
                .call::<ServiceRestartResult>(&server, control.command(), params, Call::new())
                .await
        };

        self.problem = None;
        self.gesture(control.command(), cx, work, |store, answer, cx| {
            match answer {
                Ok(answer) => {
                    store.detail = Load::Ready(answer.into());
                    store.follow_databases(cx);
                }
                Err(error) => store.problem = Some(error),
            }

            Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
        });
    }

    pub fn database_busy(&self) -> bool {
        ["db.dump", "db.import", "fs.remove"]
            .into_iter()
            .any(|key| self.pending.is(key))
    }

    pub fn is_busy(&self, key: &str) -> bool {
        self.pending.is(key)
    }

    /// Electron's `dump`: one database, or all of the engine's, written into the server's dumps folder.
    pub fn dump(&mut self, cx: &mut Context<Self>) {
        let Some((server, params)) = self.engine_call(None, cx) else {
            return;
        };
        let client = Runtime::client(cx);
        let turns = self.turns.clone();
        let work = async move {
            let _turn = turns.lock().await;

            client
                .call::<DbDumpResult>(&server, "db.dump", params, Call::new())
                .await
        };

        self.database = None;
        self.problem = None;
        self.gesture("db.dump", cx, work, |store, answer, cx| match answer {
            Ok(dumped) => {
                store.database = Some(DatabaseOutcome::Dump {
                    path: dumped.path,
                    bytes: dumped.size_bytes,
                });

                if store.dumps.is_some() {
                    store.read_dumps(cx);
                }
            }
            Err(error) => store.problem = Some(error),
        });
    }

    /// The dropped dumps of the engine, or the one a file feeds.
    pub fn import(&mut self, file: Option<&str>, cx: &mut Context<Self>) {
        let Some((server, DbDumpParams { engine, .. })) = self.engine_call(None, cx) else {
            return;
        };
        let params = match file {
            Some(file) => databases::import_of(&server, engine, file, cx),
            None => DbImportParams {
                engine,
                name: None,
                into: None,
            },
        };

        self.run_import("db.import".to_owned(), server, params, cx);
    }

    fn run_import(
        &mut self,
        key: String,
        server: String,
        params: DbImportParams,
        cx: &mut Context<Self>,
    ) {
        let client = Runtime::client(cx);
        let turns = self.turns.clone();
        let work = async move {
            let _turn = turns.lock().await;

            client
                .call::<DbImportResult>(&server, "db.import", params, Call::new())
                .await
        };

        self.database = None;
        self.problem = None;
        self.gesture(key, cx, work, |store, answer, cx| match answer {
            Ok(imported) => {
                store.database = Some(DatabaseOutcome::Import {
                    imported: imported.imported,
                });
                store.follow_databases(cx);
            }
            Err(error) => store.problem = Some(error),
        });
    }

    pub fn read_dumps(&mut self, cx: &mut Context<Self>) {
        let Some(server) = active(cx) else {
            return;
        };
        let client = Runtime::client(cx);
        let work = async move {
            client
                .call::<FsListResult>(
                    &server,
                    "fs.list",
                    json!({ "path": DUMPS_DIR }),
                    Call::new(),
                )
                .await
        };

        if !matches!(self.dumps, Some(Load::Ready(_))) {
            self.dumps = Some(Load::Loading);
        }

        self.gesture("fs.list", cx, work, |store, answer, _| {
            store.dumps = Some(Load::from_answer(answer.map(|listed| {
                listed
                    .entries
                    .into_iter()
                    .filter(|entry| entry.kind == FsStatResultKind::File)
                    .collect()
            })));
        });
    }

    pub fn remove_dump(&mut self, file: &str, cx: &mut Context<Self>) {
        let Some(server) = active(cx) else {
            return;
        };
        let client = Runtime::client(cx);
        let params = FsRemoveParams {
            path: format!("{DUMPS_DIR}/{file}"),
            recursive: None,
        };
        let work = async move {
            client
                .call::<FsRemoveResult>(&server, "fs.remove", params, Call::new())
                .await
        };

        self.problem = None;
        self.gesture("fs.remove", cx, work, |store, answer, cx| match answer {
            Ok(_) => store.read_dumps(cx),
            Err(error) => store.problem = Some(error),
        });
    }

    /// Electron's `db.shell`: the engine's own client in a server terminal; the command never leaves this store
    /// but for the tab that runs it.
    pub fn shell(&mut self, database: Option<&str>, cx: &mut Context<Self>) {
        let Some((server, params)) = self.engine_call(database.map(str::to_owned), cx) else {
            return;
        };
        let module = self.open.clone().unwrap_or_default();
        let engine = match &self.detail {
            Load::Ready(detail) => detail.name.clone(),
            _ => module.clone(),
        };
        let (key, title) = match database {
            Some(database) => (
                databases::working_key("db.shell", &server, &module, database),
                format!("{engine} · {database}"),
            ),
            None => ("db.shell".to_owned(), engine),
        };

        self.shells += 1;

        let session = format!("db-{}-{}", params.engine.as_str(), self.shells);
        let client = Runtime::client(cx);
        let turns = self.turns.clone();
        let work = async move {
            let _turn = turns.lock().await;

            client
                .call::<DbShellResult>(&server, "db.shell", params, Call::new())
                .await
        };

        self.problem = None;
        self.gesture(key, cx, work, move |store, answer, cx| match answer {
            Ok(shell) => match database_shell(&session, &shell.command) {
                Some(command) => {
                    Terminals::get(cx).update(cx, |terminals, cx| {
                        terminals.open_reserved(title, command, cx);
                    });
                }
                None => {
                    store.problem = Some(CallError::Shape {
                        cmd: "db.shell".to_owned(),
                        detail: "the command is not a single line".to_owned(),
                    });
                }
            },
            Err(error) => store.problem = Some(error),
        });
    }

    /// The last export, saved on this computer where the reader says.
    pub fn download_dump(&mut self, cx: &mut Context<Self>) {
        let (Some(server), Some(DatabaseOutcome::Dump { path, .. })) =
            (active(cx), self.database.clone())
        else {
            return;
        };
        let client = Runtime::client(cx);
        let asked = server.clone();
        let work = async move { completions(&client, &asked, "").await };

        self.problem = None;
        self.gesture("dump.download", cx, work, move |store, answer, cx| {
            let relative =
                answer.map(|named| work_root(&named.root).and_then(|root| within(&root, &path)));

            match relative {
                Ok(Some(relative)) => transfers::pick_and_download(server, relative, false, cx),
                Ok(None) => {
                    store.problem = Some(CallError::Shape {
                        cmd: "db.dump".to_owned(),
                        detail: "the dump lies outside the server's files".to_owned(),
                    });
                }
                Err(error) => store.problem = Some(error),
            }
        });
    }

    /// Files picked on this computer go to the dumps folder, each imported once it has landed.
    pub fn import_from_computer(&mut self, cx: &mut Context<Self>) {
        let (Some(server), Some(module)) = (active(cx), self.open.clone()) else {
            return;
        };

        if engine_of(&module).is_none() {
            return;
        }

        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });

        cx.spawn(async move |store, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };

            store
                .update(cx, |store, cx| {
                    store.send_dumps(&server, &module, &paths, cx)
                })
                .ok();
        })
        .detach();
    }

    fn send_dumps(
        &mut self,
        server: &str,
        module: &str,
        paths: &[PathBuf],
        cx: &mut Context<Self>,
    ) {
        let queue = transfers::queue(cx);
        let before: Vec<String> = queue
            .read(cx)
            .transfers
            .iter()
            .map(|transfer| transfer.id.clone())
            .collect();

        queue.update(cx, |queue, cx| queue.upload(server, DUMPS_DIR, paths, cx));

        let sent = queue
            .read(cx)
            .transfers
            .iter()
            .filter(|transfer| !before.contains(&transfer.id))
            .map(|transfer| PendingImport {
                transfer: transfer.id.clone(),
                server: server.to_owned(),
                module: module.to_owned(),
                name: transfer.name.clone(),
            })
            .collect::<Vec<_>>();

        if sent.is_empty() {
            return;
        }

        if self.uploads.is_none() {
            self.uploads = Some(cx.observe(&queue, Self::uploads_moved));
        }

        self.database = None;
        self.problem = None;
        self.imports.extend(sent);
        cx.notify();
    }

    /// A landed dump is imported into the database its name feeds; a failed or cancelled upload is let go.
    fn uploads_moved(&mut self, queue: Entity<Transfers>, cx: &mut Context<Self>) {
        let mut landed = Vec::new();

        self.imports.retain(|waiting| {
            let transfer = queue
                .read(cx)
                .transfers
                .iter()
                .find(|transfer| transfer.id == waiting.transfer);

            match transfer {
                Some(transfer) if transfer.status == Status::Done => {
                    landed.push(waiting.clone());
                    false
                }
                Some(transfer) => !transfer.settled(),
                None => false,
            }
        });

        for waiting in landed {
            if let Some(engine) = engine_of(&waiting.module) {
                let params = databases::import_of(&waiting.server, engine, &waiting.name, cx);

                self.run_import(
                    format!("db.import:{}", waiting.transfer),
                    waiting.server,
                    params,
                    cx,
                );
            }
        }
    }

    fn engine_call(&self, name: Option<String>, cx: &App) -> Option<(String, DbDumpParams)> {
        let engine = engine_of(self.open.as_deref()?)?;

        Some((active(cx)?, DbDumpParams { engine, name }))
    }

    pub fn forward_refused(&self) -> Option<&Refused> {
        self.forward_refused.as_ref()
    }

    /// Electron's `tunnel.forward`: the module's port on this computer, under the server's own number when free here.
    pub fn forward(&mut self, port: u16, cx: &mut Context<Self>) {
        let (Some(server), Some(module)) = (active(cx), self.open.clone()) else {
            return;
        };
        let opening = Opening {
            prefer_remote: true,
            ..Opening::default()
        };
        let opened = Forwards::get(cx).update(cx, |forwards, cx| {
            forwards.open(&server, i64::from(port), Some(&module), opening, cx)
        });

        self.forward_refused = opened.err();
        cx.notify();
    }

    pub fn dismiss_forward(&mut self, cx: &mut Context<Self>) {
        self.forward_refused = None;
        cx.notify();
    }

    pub fn pairing_problem(&self) -> Option<&PairingProblem> {
        self.pairing.as_ref()
    }

    pub fn is_pairing(&self) -> bool {
        self.pending.is(PAIR_COMMAND)
    }

    /// The tunnel is kept: T3 Code holds its paired session for weeks and reconnects whenever the tunnel is back.
    pub fn pair(&mut self, port: u16, cx: &mut Context<Self>) {
        let (Some(server), Some(module)) = (active(cx), self.open.clone()) else {
            return;
        };
        let opening = Opening {
            keep: true,
            ..Opening::default()
        };
        let opened = Forwards::get(cx).update(cx, |forwards, cx| {
            forwards.open(&server, i64::from(port), Some(&module), opening, cx)
        });

        let forward = match opened {
            Ok(forward) => forward,
            Err(refused) => {
                self.pairing = Some(PairingProblem::Forward(refused));
                cx.notify();

                return;
            }
        };

        let client = Runtime::client(cx);
        let params = AgentPairParams {
            kind: AgentPairParamsKind::T3code,
            label: pairing_label(&device_name()),
        };
        let work = async move {
            client
                .call::<AgentPairResult>(&server, PAIR_COMMAND, params, Call::new())
                .await
        };

        self.pairing = None;
        self.gesture(PAIR_COMMAND, cx, work, move |this, answer, cx| match answer
            .map(|pairing| pairing_link(&pairing.url, forward.local_port))
        {
            Ok(Some(link)) => cx.open_url(&link),
            Ok(None) => this.pairing = Some(PairingProblem::Unreadable),
            Err(error) => this.pairing = Some(PairingProblem::Agent(error)),
        });
    }

    #[cfg(test)]
    pub fn open_module(&self) -> Option<&str> {
        self.open.as_deref()
    }

    #[cfg(test)]
    pub fn unanswered(&mut self, cx: &mut Context<Self>) {
        self.detail = Load::Loading;
        cx.notify();
    }

    #[cfg(test)]
    pub fn answered(&mut self, detail: ServiceDetail, cx: &mut Context<Self>) {
        self.detail = Load::Ready(detail);
        self.configure(cx);
        cx.notify();
    }
}

/// The manifests say what a removal costs; read when a page opens, never from a draw, so a refused read cannot loop.
fn load_catalog(server: &str, cx: &mut App) {
    let catalog = Catalog::get(cx);

    if catalog.read(cx).holds(server) {
        return;
    }

    let installed: Vec<String> = Snapshot::get(cx)
        .read(cx)
        .of(Some(server))
        .map(|snapshot| {
            snapshot
                .services
                .iter()
                .map(|service| service.id.clone())
                .collect()
        })
        .unwrap_or_default();

    catalog.update(cx, |catalog, cx| catalog.load(server, installed, None, cx));
}

/// The tunnel the open page is the module of, once read: another provider's routes are not this page's.
pub fn exposure_of<'a>(
    open: Option<&str>,
    tunnel: Option<&'a TunnelStatusResult>,
) -> Option<&'a TunnelStatusResult> {
    let provider = open?.strip_prefix(EXPOSURE_PREFIX)?;

    tunnel.filter(|tunnel| {
        tunnel.installed
            && tunnel
                .provider
                .is_some_and(|held| held.as_str() == provider)
    })
}

fn reading(server: &str, module: &str) -> String {
    format!("service.status:{server}:{module}")
}

fn active(cx: &App) -> Option<String> {
    Servers::get(cx).read(cx).active().map(str::to_owned)
}
