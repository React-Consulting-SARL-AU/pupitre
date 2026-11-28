use std::time::{Duration, Instant};

use agent_client::{Call, CallError};
use contract::Event;
use contract::schema::ReportResult;
use futures::channel::mpsc;
use futures::{FutureExt, StreamExt, select};
use gpui::{App, AppContext, Context, Entity, Global, Task};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::duration::human_ms;
use super::managed::{self, Managed, merged as joined};
use super::progress::{
    ModuleProgress, ModuleStatus, StepEntry, StepStatus, done_count, elapsed_ms, pending, record,
    settled_by, shaped, step_of,
};
use crate::i18n;
use crate::runtime::Runtime;
use crate::stores::channels::{Channels, Reconnected};
use crate::views::catalog::secrets::Vault;
use crate::views::catalog::store::{Catalog, deferring, refused_fields};

const LOG_KEPT: usize = 500;
const REPORT_POLL: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct InstallResult {
    pub failed: Vec<String>,
    pub warned: Vec<String>,
    pub report_path: String,
}

/// The verdict names its server, so a screen opened on another one never shows it.
#[derive(Debug)]
pub enum InstallState {
    Idle,
    Running,
    Done {
        server: String,
        result: InstallResult,
    },
    Failed {
        server: String,
        error: CallError,
    },
}

#[derive(Clone, Debug, Default)]
pub struct Requested {
    pub modules: Vec<String>,
    pub config: Map<String, Value>,
    /// Kept so a replay leaves these modules unconfigured too.
    pub defer: Vec<String>,
}

/// One install run on one server: its modules' steps as the agent tells them, then its verdict.
pub struct Install {
    pub state: InstallState,
    pub modules: Vec<ModuleProgress>,
    pub log: Vec<String>,
    pub requested: Requested,
    pub secrets_dropped: bool,
    poll: Duration,
    /// Bumped by every run and reset, so an older report poll stops.
    turn: u64,
    /// The verdict before a replay, which the replay's own merges into.
    earlier: Option<InstallResult>,
    run: Option<Task<()>>,
    /// The selection and answers this run installs: the add flow's, or one module's reconfiguration.
    catalog: Entity<Catalog>,
}

struct Held(Entity<Install>);

impl Global for Held {}

/// What the agent's answer left: the verdict, and whether the vault still holds what was typed.
pub struct Ending {
    pub answer: Result<InstallResult, CallError>,
    pub vault_held: bool,
}

fn only(config: &Map<String, Value>, modules: &[String]) -> Map<String, Value> {
    modules
        .iter()
        .map(|id| {
            (
                id.clone(),
                config.get(id).cloned().unwrap_or_else(|| json!({})),
            )
        })
        .collect()
}

fn merged(before: &InstallResult, after: InstallResult, replayed: &[String]) -> InstallResult {
    let others = |ids: &[String]| -> Vec<String> {
        ids.iter()
            .filter(|id| !replayed.contains(id))
            .cloned()
            .collect()
    };

    InstallResult {
        failed: [others(&before.failed), after.failed].concat(),
        warned: [others(&before.warned), after.warned].concat(),
        report_path: after.report_path,
    }
}

fn from_report(report: &ReportResult) -> Vec<ModuleProgress> {
    report
        .modules
        .iter()
        .map(|module| {
            let steps = module
                .steps
                .iter()
                .map(|step| StepEntry {
                    step: step.step.clone(),
                    status: StepStatus::parse(step.status.as_str()).unwrap_or(StepStatus::Ok),
                    ms: step.ms,
                    replay: step.replay.clone(),
                    message: step.message.clone(),
                    since: None,
                })
                .collect();

            shaped(&module.id, steps)
        })
        .collect()
}

impl Install {
    fn new(catalog: Entity<Catalog>) -> Self {
        Self {
            catalog,
            state: InstallState::Idle,
            modules: Vec::new(),
            log: Vec::new(),
            requested: Requested::default(),
            secrets_dropped: false,
            poll: REPORT_POLL,
            turn: 0,
            earlier: None,
            run: None,
        }
    }

    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let catalog = Catalog::get(cx);
        let install = Self::on(catalog, cx);

        cx.set_global(Held(install.clone()));
        install
    }

    /// A run of its own over the answers of `catalog`, beside the add flow's.
    pub fn on(catalog: Entity<Catalog>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let channels = Channels::get(cx);

            cx.subscribe(
                &channels,
                |install: &mut Self, _, back: &Reconnected, cx| {
                    install.link_back(&back.server, cx);
                },
            )
            .detach();

            Self::new(catalog)
        })
    }

    /// A returning channel reads the report back rather than redoing what the agent did unwatched.
    fn link_back(&mut self, server: &str, cx: &mut Context<Self>) {
        let cut_here =
            matches!(&self.state, InstallState::Failed { server: held, .. } if held == server);

        if cut_here && self.touched() {
            self.follow(server, cx);
        }
    }

    #[cfg(test)]
    pub fn poll_every(&mut self, poll: Duration) {
        self.poll = poll;
    }

    pub fn counts(&self) -> (usize, usize) {
        (done_count(&self.modules), self.modules.len())
    }

    /// True once any module started: the machine has already changed.
    pub fn touched(&self) -> bool {
        self.modules
            .iter()
            .any(|module| module.status != ModuleStatus::Pending)
    }

    pub fn elapsed(&self) -> u64 {
        elapsed_ms(&self.modules)
    }

    pub fn working(&self) -> bool {
        matches!(self.state, InstallState::Running)
    }

    pub fn failed(&self) -> Vec<String> {
        match &self.state {
            InstallState::Done { result, .. } => result.failed.clone(),
            _ => self
                .modules
                .iter()
                .filter(|module| module.status == ModuleStatus::Fail)
                .map(|module| module.id.clone())
                .collect(),
        }
    }

    #[cfg(test)]
    pub fn warned(&self) -> Vec<String> {
        match &self.state {
            InstallState::Done { result, .. } => result.warned.clone(),
            _ => Vec::new(),
        }
    }

    pub fn start(
        &mut self,
        server: &str,
        modules: Vec<String>,
        config: Map<String, Value>,
        defer: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.requested = Requested {
            modules: modules.clone(),
            config: config.clone(),
            defer: defer.clone(),
        };

        self.run(server, modules, config, false, defer, cx);
    }

    /// What the catalogue chose, its configuration, and what among it waits to be configured later.
    pub fn start_chosen(&mut self, server: &str, cx: &mut Context<Self>) {
        let (modules, config, defer) = self.catalog.read_with(cx, |catalog, _| {
            let defer = catalog
                .deferred
                .iter()
                .filter(|one| catalog.selected.contains(one))
                .cloned()
                .collect();

            (catalog.selected.clone(), catalog.config(), defer)
        });

        self.start(server, modules, config, defer, cx);
    }

    /// `config` is given only when the reader has just retyped that module's answers.
    pub fn replay(
        &mut self,
        server: &str,
        module: &str,
        config: Option<Map<String, Value>>,
        cx: &mut Context<Self>,
    ) {
        if !self.requested.modules.iter().any(|one| one == module) {
            return;
        }

        if let Some(retyped) = config.and_then(|config| config.get(module).cloned()) {
            self.requested.config.insert(module.to_owned(), retyped);
        }

        let modules = vec![module.to_owned()];

        self.run_again(server, modules, cx);
    }

    pub fn replay_failed(&mut self, server: &str, cx: &mut Context<Self>) {
        let failed = self.failed();

        if failed.is_empty() {
            return;
        }

        self.run_again(server, failed, cx);
    }

    fn run_again(&mut self, server: &str, modules: Vec<String>, cx: &mut Context<Self>) {
        let config = only(&self.requested.config, &modules);
        let defer = self
            .requested
            .defer
            .iter()
            .filter(|one| modules.contains(one))
            .cloned()
            .collect();

        self.run(server, modules, config, true, defer, cx);
    }

    /// Resets the modules it runs to waiting; a replay keeps the journal and merges its verdict later.
    pub fn begin(&mut self, modules: &[String], again: bool) {
        self.turn += 1;
        self.earlier = match &self.state {
            InstallState::Done { result, .. } => Some(result.clone()),
            _ => None,
        };
        self.state = InstallState::Running;
        self.secrets_dropped = false;

        if again {
            for module in self
                .modules
                .iter_mut()
                .filter(|one| modules.contains(&one.id))
            {
                *module = pending(std::slice::from_ref(&module.id)).remove(0);
            }
        } else {
            self.log.clear();
            self.modules = pending(modules);
        }
    }

    pub fn note(&mut self, event: &Event, cx: &App) {
        let now = Instant::now();
        let step = step_of(event, now);
        let line = match (&step, event.event.as_str()) {
            (_, "log") => event.text("line").map(str::to_owned),
            (Some((module, entry)), _) if entry.status != StepStatus::Start => Some(format!(
                "{module} · {} · {} · {}",
                entry.step,
                entry.status.as_str(),
                human_ms(i18n::locale(cx), entry.ms)
            )),
            _ => None,
        };

        if let Some(line) = line {
            self.log.push(line);

            let over = self.log.len().saturating_sub(LOG_KEPT);

            self.log.drain(..over);
        }

        if let Some((module, entry)) = step {
            record(&mut self.modules, &module, entry);
        }
    }

    /// Modules the agent said little of take the verdict, so no step keeps spinning after the end.
    pub fn finish(&mut self, server: &str, ran: &[String], ending: Ending, cx: &mut Context<Self>) {
        let busy = matches!(&ending.answer, Err(error) if error.code() == "busy");

        if busy {
            self.follow(server, cx);
            return;
        }

        if let Err(error) = &ending.answer {
            let catalog = self.catalog.clone();

            if let Some(problems) = refused_fields(error) {
                catalog.update(cx, |catalog, cx| catalog.note_problems(problems, cx));
            }

            if !ending.vault_held {
                self.secrets_dropped = catalog.read(cx).typed_secrets();
                catalog.update(cx, |catalog, cx| catalog.drop_secrets(cx));
            }
        }

        let kept = self.earlier.take();

        self.state = match ending.answer {
            Ok(result) => {
                for module in self
                    .modules
                    .iter_mut()
                    .filter(|one| ran.contains(&one.id) && !one.status.is_terminal())
                {
                    *module = settled_by(module, result.failed.contains(&module.id));
                }

                InstallState::Done {
                    server: server.to_owned(),
                    result: match kept {
                        Some(before) => merged(&before, result, ran),
                        None => result,
                    },
                }
            }
            Err(error) => InstallState::Failed {
                server: server.to_owned(),
                error,
            },
        };
        cx.notify();
    }

    fn run(
        &mut self,
        server: &str,
        modules: Vec<String>,
        config: Map<String, Value>,
        again: bool,
        defer: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.begin(&modules, again);
        cx.notify();

        let client = Runtime::client(cx);
        let vault = Vault::global(cx);
        let typed = vault.holds_any(server);
        let line = vault.line(server, &modules);
        // A deferred module gets no managed values, an account token least of all: it goes on without one.
        let asked: Vec<String> = modules
            .iter()
            .filter(|id| !defer.contains(id))
            .cloned()
            .collect();
        let connected = managed::provided(cx);
        let (manifests, restored) = self.catalog.read_with(cx, |catalog, _| {
            (catalog.modules().to_vec(), catalog.restored())
        });
        let words = &i18n::locale(cx).strings().install;
        let target = server.to_owned();

        self.run = Some(cx.spawn(async move |this, cx| {
            let given = match connected {
                Some(connected) => {
                    let request = managed::Request {
                        server: target.clone(),
                        modules: asked.clone(),
                        manifests,
                        lenient: restored,
                    };

                    managed::resolve(&client, request, connected, cx).await
                }
                None => Ok(Managed::default()),
            };

            let given = match given {
                Ok(given) => given,
                Err(refusal) => {
                    let _ = this.update(cx, |install, cx| {
                        let ending = Ending {
                            answer: Err(CallError::Agent(Box::new(refusal.worded(words)))),
                            vault_held: typed,
                        };

                        install.finish(&target, &modules, ending, cx);
                    });

                    return;
                }
            };

            let line = joined(line, &given.secrets);
            let carries = !line.is_empty();
            let params = deferring(
                json!({
                    "config": only(&joined(config, &given.config), &asked),
                    "modules": modules,
                    "secrets_stdin": carries,
                }),
                &defer,
            );
            let (sender, mut events) = mpsc::unbounded::<Event>();
            let mut call = Call::new().on_event(move |event| {
                let _ = sender.unbounded_send(event);
            });

            if carries {
                call = call.secrets(Value::Object(line));
            }

            let answer = client
                .request(&target, "install", Some(params), call)
                .fuse();
            let mut answer = std::pin::pin!(answer);
            let mut taken = false;

            let answer = loop {
                select! {
                    event = events.next() => {
                        let Some(event) = event else { continue };

                        taken |= event.event == "step";

                        let _ = this.update(cx, |install, cx| {
                            install.note(&event, cx);
                            cx.notify();
                        });
                    }
                    answer = answer => break answer,
                }
            };

            while let Ok(event) = events.try_recv() {
                let _ = this.update(cx, |install, cx| install.note(&event, cx));
            }

            let answer = answer.and_then(|value| {
                serde_json::from_value::<InstallResult>(value).map_err(|error| CallError::Shape {
                    cmd: "install".to_owned(),
                    detail: error.to_string(),
                })
            });
            let accepted = answer.is_ok() || taken;

            let _ = this.update(cx, |install, cx| {
                if accepted {
                    Vault::global(cx).forget(&target);
                }

                let ending = Ending {
                    answer,
                    vault_held: typed && !accepted,
                };

                install.finish(&target, &modules, ending, cx);
            });
        }));
    }

    /// An empty `finished_at` means the machine is still at work: the report is read until the run is over.
    pub fn follow(&mut self, server: &str, cx: &mut Context<Self>) {
        self.turn += 1;

        let turn = self.turn;
        let client = Runtime::client(cx);
        let poll = self.poll;
        let target = server.to_owned();

        self.run = Some(cx.spawn(async move |this, cx| {
            loop {
                let answer = client
                    .call::<ReportResult>(&target, "report", json!({}), Call::new())
                    .await;

                let finished = this.update(cx, |install, cx| {
                    if install.turn != turn {
                        return true;
                    }

                    let finished = install.read_report(&target, answer);

                    cx.notify();
                    finished
                });

                if finished.unwrap_or(true) {
                    return;
                }

                cx.background_executor().timer(poll).await;
            }
        }));
    }

    /// Returns whether the reading is over: the report is finished, or it could not be read.
    pub fn read_report(&mut self, server: &str, answer: Result<ReportResult, CallError>) -> bool {
        let server = server.to_owned();

        match answer {
            Err(error) => {
                self.state = InstallState::Failed { server, error };
                true
            }
            Ok(report) => {
                let finished = !report.finished_at.is_empty();

                self.modules = from_report(&report);
                self.state = if finished {
                    InstallState::Done {
                        server,
                        result: InstallResult {
                            failed: report.failed,
                            warned: report.warned,
                            report_path: report.report_path,
                        },
                    }
                } else {
                    InstallState::Running
                };

                finished
            }
        }
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        self.run = None;
        self.state = InstallState::Idle;
        self.log.clear();
        self.modules.clear();
        self.requested = Requested::default();
        self.secrets_dropped = false;
        cx.notify();
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
