use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use agent_client::AgentClient;
use agent_client::agent_binary::CarriedRelease;
use agent_client::probe::ProbeFailure;
use contract::Event;
use contract::compat::Compatibility;
use contract::schema::{AgentMigrateResult, ConfigState, InstallResult, ProbeResult};
use futures::FutureExt;
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use futures::future::LocalBoxFuture;
use gpui::{App, AppContext, BackgroundExecutor, Context, Entity, Global, Subscription, Task};
use platform::{
    AgentUpdateDeps, AgentUpdateState, AgentUpgradeOutcome, LatestAgentRelease, UpdateError,
    VersionOrder, owes_migration, read_agent_update, run_agent_upgrade, run_migrate,
    run_module_upgrade,
};

use crate::runtime::{Runtime, Source};
use crate::stores::servers::{Servers, Switched};
use crate::stores::snapshot::Snapshot;
use crate::views::install::progress::{ModuleProgress, pending, record, step_of};

const AI_PREFIX: &str = "ai.";
const BEAT: Duration = Duration::from_secs(15);
const RELEASE_FRESH: Duration = Duration::from_secs(600);
const DEMO_OFFER: &str = "2.8.0";
const DEMO_NOTE: &str = "Port spans follow a project's processes across restarts.";
const DEMO_SIGNATURE: &str = "demo";

/// The agent update calls, so a test stands in for the server and the demo answers from its recordings.
pub trait UpdateRun {
    fn read(
        &self,
        server: String,
    ) -> LocalBoxFuture<'static, Result<AgentUpdateState, UpdateError>>;

    fn upgrade(
        &self,
        server: String,
        events: UnboundedSender<Event>,
    ) -> LocalBoxFuture<'static, Result<AgentUpgradeOutcome, UpdateError>>;

    fn migrate(
        &self,
        server: String,
    ) -> LocalBoxFuture<'static, Result<Option<AgentMigrateResult>, UpdateError>>;

    /// `declared`: the modules the server offers, read by the caller.
    fn modules(
        &self,
        server: String,
        modules: Vec<String>,
        declared: Vec<String>,
        events: UnboundedSender<Event>,
    ) -> LocalBoxFuture<'static, Result<InstallResult, UpdateError>>;
}

pub type Carried = Arc<dyn Fn(&str) -> Option<CarriedRelease> + Send + Sync>;
/// The shell probe of a server, blocking: run off the interface thread.
pub type Probe = Arc<dyn Fn(&str) -> Result<ProbeResult, ProbeFailure> + Send + Sync>;
/// The platform's latest release for an architecture, blocking: run off the interface thread.
pub type Published = Arc<dyn Fn(&str) -> Option<LatestAgentRelease> + Send + Sync>;
/// By architecture: when it was last asked, and what the platform answered.
type Fetched = Arc<Mutex<HashMap<String, (Instant, Option<LatestAgentRelease>)>>>;

/// The platform's releases as last fetched: a read never waits on the network, the next beat sees the answer.
pub struct Releases {
    fetch: Published,
    held: Fetched,
    executor: BackgroundExecutor,
}

impl Releases {
    pub fn new(fetch: Published, executor: BackgroundExecutor) -> Self {
        Self {
            fetch,
            held: Arc::default(),
            executor,
        }
    }

    pub fn known(&self, arch: &str) -> Option<LatestAgentRelease> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = held.get(arch);
        let known = entry.and_then(|(_, release)| release.clone());

        if entry.is_none_or(|(at, _)| at.elapsed() > RELEASE_FRESH) {
            held.insert(arch.to_owned(), (Instant::now(), known.clone()));

            let (fetch, shared, arch) = (self.fetch.clone(), self.held.clone(), arch.to_owned());

            self.executor
                .spawn(async move {
                    let release = fetch(&arch);

                    shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(arch, (Instant::now(), release));
                })
                .detach();
        }

        known
    }
}

/// `platform::agent_update` over the run's agent client.
pub struct ClientRun {
    pub client: Arc<AgentClient>,
    /// The agent this app carries, by architecture.
    pub carried: Carried,
    pub probe: Probe,
    pub releases: Arc<Releases>,
    pub executor: BackgroundExecutor,
    pub app_version: &'static str,
}

/// What `--demo` carries over its recorded agent, so the banner has something to offer.
fn demo_release(arch: &str) -> Option<CarriedRelease> {
    Some(CarriedRelease {
        agent: agent_client::agent_binary::CarriedAgent {
            version: DEMO_OFFER.to_owned(),
            arch: arch.to_owned(),
            notes: vec![DEMO_NOTE.to_owned()],
            signed: true,
        },
        signature: Some(DEMO_SIGNATURE.to_owned()),
    })
}

fn no_probe(_: &str) -> Result<ProbeResult, ProbeFailure> {
    Err(ProbeFailure::Unreadable)
}

impl ClientRun {
    /// The run's client with nothing probed or published: the demo's, or a run nobody provided.
    pub fn bare(client: Arc<AgentClient>, carried: Carried, executor: BackgroundExecutor) -> Self {
        Self {
            client,
            carried,
            probe: Arc::new(no_probe),
            releases: Arc::new(Releases::new(Arc::new(|_| None), executor.clone())),
            executor,
            app_version: env!("CARGO_PKG_VERSION"),
        }
    }
}

impl UpdateRun for ClientRun {
    fn read(
        &self,
        server: String,
    ) -> LocalBoxFuture<'static, Result<AgentUpdateState, UpdateError>> {
        let (client, carried, releases, version) = (
            self.client.clone(),
            self.carried.clone(),
            self.releases.clone(),
            self.app_version,
        );

        async move {
            let carried = |arch: &str| carried(arch);
            let published = |arch: &str| releases.known(arch);
            let deps = AgentUpdateDeps {
                client: client.as_ref(),
                probe: &no_probe,
                carried: &carried,
                published: &published,
                declared: &|_| Ok(Vec::new()),
                app_version: version,
            };

            read_agent_update(&server, &deps).await
        }
        .boxed_local()
    }

    /// A server whose agent never answered this run is probed first, off the interface thread, in case it is needed.
    fn upgrade(
        &self,
        server: String,
        events: UnboundedSender<Event>,
    ) -> LocalBoxFuture<'static, Result<AgentUpgradeOutcome, UpdateError>> {
        let (client, carried, releases, version) = (
            self.client.clone(),
            self.carried.clone(),
            self.releases.clone(),
            self.app_version,
        );
        let (probe, executor) = (self.probe.clone(), self.executor.clone());

        async move {
            let probed = if client.session(&server).is_none() {
                let server = server.clone();

                executor.spawn(async move { probe(&server) }).await
            } else {
                Err(ProbeFailure::Unreadable)
            };
            let probe = move |_: &str| probed.clone();
            let carried = |arch: &str| carried(arch);
            let published = |arch: &str| releases.known(arch);
            let deps = AgentUpdateDeps {
                client: client.as_ref(),
                probe: &probe,
                carried: &carried,
                published: &published,
                declared: &|_| Ok(Vec::new()),
                app_version: version,
            };

            run_agent_upgrade(
                &server,
                move |event| drop(events.unbounded_send(event)),
                &deps,
            )
            .await
        }
        .boxed_local()
    }

    fn migrate(
        &self,
        server: String,
    ) -> LocalBoxFuture<'static, Result<Option<AgentMigrateResult>, UpdateError>> {
        let client = self.client.clone();

        async move { run_migrate(&server, client.as_ref()).await }.boxed_local()
    }

    fn modules(
        &self,
        server: String,
        modules: Vec<String>,
        declared: Vec<String>,
        events: UnboundedSender<Event>,
    ) -> LocalBoxFuture<'static, Result<InstallResult, UpdateError>> {
        let (client, carried, releases, version) = (
            self.client.clone(),
            self.carried.clone(),
            self.releases.clone(),
            self.app_version,
        );

        async move {
            let carried = |arch: &str| carried(arch);
            let published = |arch: &str| releases.known(arch);
            let declared = move |_: &str| Ok(declared.clone());
            let deps = AgentUpdateDeps {
                client: client.as_ref(),
                probe: &no_probe,
                carried: &carried,
                published: &published,
                declared: &declared,
                app_version: version,
            };

            run_module_upgrade(
                &server,
                &modules,
                move |event| drop(events.unbounded_send(event)),
                &deps,
            )
            .await
        }
        .boxed_local()
    }
}

/// One gesture's course on the server shown.
#[derive(Clone, Debug, Default)]
pub enum Phase<T> {
    #[default]
    Idle,
    Running,
    Done(T),
    Failed(UpdateError),
}

impl<T> Phase<T> {
    pub fn running(&self) -> bool {
        matches!(self, Self::Running)
    }
}

/// Electron's `stores/agent-update.ts`.
pub struct AgentUpdate {
    run: Rc<dyn UpdateRun>,
    server: Option<String>,
    pub state: Option<Result<AgentUpdateState, UpdateError>>,
    pub upgrade: Phase<AgentUpgradeOutcome>,
    pub migration: Phase<Option<AgentMigrateResult>>,
    pub modules: Phase<InstallResult>,
    pub journal: Vec<String>,
    pub steps: Vec<ModuleProgress>,
    /// The dismissed offer's version, so a newer release opens the banner again.
    hidden: Option<String>,
    beat: Option<Task<()>>,
    work: Option<Task<()>>,
    _switched: Subscription,
}

struct Held(Entity<AgentUpdate>);

impl Global for Held {}

struct Provided(Rc<dyn UpdateRun>);

impl Global for Provided {}

/// Given at boot by whoever holds the carried agent; without it the run's client answers with none carried.
pub fn provide(run: Rc<dyn UpdateRun>, cx: &mut App) {
    cx.set_global(Provided(run));
}

/// Whether the banner speaks at all: a configuration owed, an agent too old, or a version apart.
pub fn announces(state: &AgentUpdateState, hidden: Option<&str>) -> bool {
    if owes_migration(state.config.as_ref()) || state.verdict == Compatibility::AgentTooOld {
        return true;
    }

    match state.order {
        VersionOrder::Ahead => state
            .offer
            .as_ref()
            .is_some_and(|offer| Some(offer.agent.version.as_str()) != hidden),
        VersionOrder::Behind => true,
        VersionOrder::Same | VersionOrder::Unknown => false,
    }
}

/// The installed modules whose `upgrade` lays the agent's context into the AI agents.
pub fn ai_modules(installed: &[String]) -> Vec<String> {
    installed
        .iter()
        .filter(|id| id.starts_with(AI_PREFIX))
        .cloned()
        .collect()
}

impl AgentUpdate {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let demo = Runtime::get(cx).source == Source::Demo;
        let run = cx.try_global::<Provided>().map_or_else(
            || {
                let carried: Carried = if demo {
                    Arc::new(demo_release)
                } else {
                    Arc::new(|_| None)
                };

                Rc::new(ClientRun::bare(
                    Runtime::client(cx),
                    carried,
                    cx.background_executor().clone(),
                )) as Rc<dyn UpdateRun>
            },
            |provided| provided.0.clone(),
        );

        Self::with(run, cx)
    }

    pub fn with(run: Rc<dyn UpdateRun>, cx: &mut App) -> Entity<Self> {
        let servers = Servers::get(cx);
        let update = cx.new(|cx| {
            let switched = cx.subscribe(&servers, |update: &mut Self, _, _: &Switched, cx| {
                update.forget(cx);
                update.server = Servers::get(cx).read(cx).active().map(str::to_owned);
                update.follow(cx);
            });
            let mut update = Self {
                run,
                server: Servers::get(cx).read(cx).active().map(str::to_owned),
                state: None,
                upgrade: Phase::Idle,
                migration: Phase::Idle,
                modules: Phase::Idle,
                journal: Vec::new(),
                steps: Vec::new(),
                hidden: None,
                beat: None,
                work: None,
                _switched: switched,
            };

            update.follow(cx);
            update
        });

        cx.set_global(Held(update.clone()));
        update
    }

    pub fn server(&self) -> Option<&str> {
        self.server.as_deref()
    }

    pub fn hidden(&self) -> Option<&str> {
        self.hidden.as_deref()
    }

    /// Read at once, then on the beat, skipped while a gesture runs: the channel drops as the agent restarts.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            self.beat = None;
            return;
        };

        self.beat = Some(cx.spawn(async move |this, cx| {
            loop {
                let asked = this.update(cx, |this, _| {
                    let busy = this.upgrade.running() || this.migration.running();

                    (!busy).then(|| this.run.read(server.clone()))
                });

                let Ok(asked) = asked else {
                    return;
                };

                if let Some(read) = asked {
                    let answer = read.await;
                    let kept = this.update(cx, |this, cx| this.take(&server, answer, cx));

                    if kept.is_err() {
                        return;
                    }
                }

                cx.background_executor().timer(BEAT).await;
            }
        }));
    }

    pub fn take(
        &mut self,
        server: &str,
        answer: Result<AgentUpdateState, UpdateError>,
        cx: &mut Context<Self>,
    ) {
        if self.server.as_deref() != Some(server) {
            return;
        }

        self.state = Some(answer);
        cx.notify();
    }

    fn reread(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let read = self.run.read(server.clone());

        self.beat = Some(cx.spawn(async move |this, cx| {
            let answer = read.await;

            let _ = this.update(cx, |this, cx| {
                this.take(&server, answer, cx);
                this.follow_later(cx);
            });
        }));
    }

    fn follow_later(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };

        self.beat = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BEAT).await;

            let _ = this.update(cx, |this, cx| {
                if this.server.as_deref() == Some(server.as_str()) {
                    this.follow(cx);
                }
            });
        }));
    }

    fn listen(&mut self, cx: &mut Context<Self>) -> (UnboundedSender<Event>, Task<()>) {
        let (sender, mut received) = unbounded::<Event>();
        let task = cx.spawn(async move |this, cx| {
            while let Some(event) = received.next().await {
                let _ = this.update(cx, |this, cx| this.note(&event, cx));
            }
        });

        (sender, task)
    }

    fn note(&mut self, event: &Event, cx: &mut Context<Self>) {
        if event.event == "log"
            && let Some(line) = event.text("line")
        {
            self.journal.push(line.to_owned());
        }

        if let Some((module, entry)) = step_of(event, Instant::now()) {
            record(&mut self.steps, &module, entry);
        }

        cx.notify();
    }

    fn installed(&self, cx: &App) -> Vec<String> {
        Snapshot::get(cx)
            .read(cx)
            .of(self.server.as_deref())
            .map(|snapshot| {
                snapshot
                    .services
                    .iter()
                    .map(|service| service.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `agent.upgrade`, the channel closed, `agent.migrate`; the AI modules only once nothing is owed.
    pub fn upgrade_agent(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };

        if self.upgrade.running() {
            return;
        }

        let (events, listening) = self.listen(cx);
        let upgrade = self.run.upgrade(server.clone(), events);

        self.journal.clear();
        self.upgrade = Phase::Running;
        self.migration = Phase::Running;
        self.work = Some(cx.spawn(async move |this, cx| {
            let answer = upgrade.await;

            drop(listening);

            let _ = this.update(cx, |this, cx| {
                if this.server.as_deref() != Some(server.as_str()) {
                    return;
                }

                match answer {
                    Ok(outcome) => {
                        let owed = outcome
                            .migration
                            .as_ref()
                            .is_some_and(|migration| migration.state != ConfigState::Current);
                        let integrations = ai_modules(&this.installed(cx));

                        this.migration = Phase::Done(outcome.migration.clone());
                        this.upgrade = Phase::Done(outcome);
                        this.reread(cx);

                        if !owed && !integrations.is_empty() {
                            this.upgrade_modules(integrations, cx);
                        }
                    }
                    Err(error) => {
                        this.migration = Phase::Idle;
                        this.upgrade = Phase::Failed(error);
                    }
                }

                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Only a retry: the first migration already ran when the upgraded agent started.
    pub fn migrate_config(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };

        if self.migration.running() {
            return;
        }

        let migrate = self.run.migrate(server.clone());

        self.migration = Phase::Running;
        self.work = Some(cx.spawn(async move |this, cx| {
            let answer = migrate.await;

            let _ = this.update(cx, |this, cx| {
                if this.server.as_deref() != Some(server.as_str()) {
                    return;
                }

                this.migration = match answer {
                    Ok(result) => Phase::Done(result),
                    Err(error) => Phase::Failed(error),
                };
                this.reread(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn upgrade_modules(&mut self, modules: Vec<String>, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };

        if self.modules.running() {
            return;
        }

        let declared = self.installed(cx);
        let (events, listening) = self.listen(cx);
        let run = self
            .run
            .modules(server.clone(), modules.clone(), declared, events);

        self.modules = Phase::Running;
        self.steps = pending(&modules);
        self.work = Some(cx.spawn(async move |this, cx| {
            let answer = run.await;

            drop(listening);

            let _ = this.update(cx, |this, cx| {
                if this.server.as_deref() != Some(server.as_str()) {
                    return;
                }

                this.modules = match answer {
                    Ok(result) => Phase::Done(result),
                    Err(error) => Phase::Failed(error),
                };
                Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn hide(&mut self, cx: &mut Context<Self>) {
        self.hidden = match &self.state {
            Some(Ok(state)) => state
                .offer
                .as_ref()
                .map(|offer| offer.agent.version.clone()),
            _ => None,
        };
        cx.notify();
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        self.state = None;
        self.upgrade = Phase::Idle;
        self.migration = Phase::Idle;
        self.modules = Phase::Idle;
        self.journal.clear();
        self.steps.clear();
        self.work = None;
        cx.notify();
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
