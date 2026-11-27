use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_client::probe::{PROBE_TIMEOUT, ProbeFailure, run_shell_probe};
use agent_client::{AgentClient, Call, CallError, Refusal};
use contract::Event as AgentEvent;
use contract::schema::{HardenParams, HardenResult, ProbeResult};
use futures::channel::mpsc::unbounded;
use futures::future::Shared;
use futures::{FutureExt, StreamExt};
use gpui::{App, AppContext, AsyncApp, Context, Entity, Global, Task, WeakEntity};
use platform::judged_for_app;
use serde_json::{Value, json};

use super::delivery::{Delivery, SendPhase, courier, provide};
use super::demo::DemoMachines;
use super::harden::{HARDEN_USER, HardenDeps, HardenOutcome, HardenUpdate, run_securing};
use super::machine::{CLOSED, Effect, Event, MachineState, Step, can_go_back, transition};
use super::restore::restores;
use crate::memory::{recall, remember};
use crate::runtime::sudo::{Secured, SudoRefused, secure};
use crate::runtime::{Runtime, Source};
use crate::stores::account::AccountArea;
use crate::stores::load::Load;
use crate::views::catalog::selection::{Values, restored};
use crate::views::catalog::store::Catalog;
use crate::views::fleet::Fleet;
use crate::views::install::progress::{StepEntry, step_of, with_step};
use crate::views::install::store::{Install, InstallState};
use crate::views::servers::{ListChanged, ServersArea};

/// Typing in the configuration writes the shelf once it pauses this long.
const DRAFT_PAUSE: Duration = Duration::from_millis(400);

/// Electron's `pupitre.onboarding` shelf: where an interrupted onboarding picks up again.
const SHELF: &str = "onboarding";

/// A bare machine runs the same script over SSH as the agent's `probe`: both give the same report.
const PROBE_SCRIPT: &str = include_str!("../../../resources/probe.sh");

#[derive(Clone, Debug, PartialEq)]
pub enum ProbeRefusal {
    Call(CallError),
    Shell(ProbeFailure),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inspection {
    Idle,
    Running {
        server_id: String,
    },
    Done {
        server_id: String,
        probe: ProbeResult,
    },
    Failed {
        server_id: String,
        refusal: ProbeRefusal,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Hardening {
    Idle,
    /// Sent, but waiting behind a longer command on the same channel.
    Queued {
        server_id: String,
    },
    Running {
        server_id: String,
    },
    Switching {
        server_id: String,
        user: String,
    },
    Done {
        server_id: String,
        outcome: HardenOutcome,
    },
    Failed {
        server_id: String,
        error: CallError,
    },
}

/// Electron's `useOnboarding`, with the inspection and the hardening it drives: the machine decides, this runs.
pub struct Onboarding {
    pub machine: MachineState,
    /// True while a relaunch reads the machine again, before any screen acts.
    pub recovering: bool,
    pub inspection: Inspection,
    /// Outlives the screen: later screens weigh services against each machine's last report.
    pub probes: HashMap<String, ProbeResult>,
    pub hardening: Hardening,
    pub harden_steps: Vec<StepEntry>,
    pub delivery: Delivery,
    probing: Option<(String, Shared<Task<()>>)>,
    harden_task: Option<Task<()>>,
    delivering: Option<Task<()>>,
    drafting: Option<Task<()>>,
    restoring: Option<gpui::Subscription>,
    /// Only a demo run has machines that answer neither ssh nor an agent yet.
    demo: Option<Rc<DemoMachines>>,
    /// Bumped per sequence so work an earlier one left waiting is dropped.
    sequence: u64,
}

struct Held(Entity<Onboarding>);

impl Global for Held {}

/// The shelf as the Electron app wrote it: the catalogue's draft is carried through untouched.
fn saved(cx: &App) -> Option<(Step, Option<String>, bool, Option<String>)> {
    let shelf = recall(cx, SHELF)?;
    let step = Step::parse(shelf.get("step")?.as_str()?)?;
    let server_id = shelf
        .get("serverId")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let installed = shelf.get("installed").and_then(Value::as_bool) == Some(true);
    let restored = shelf
        .get("restored")
        .and_then(|restored| restored.get("backupId"))
        .and_then(Value::as_str)
        .map(str::to_owned);

    Some((step, server_id, installed, restored))
}

impl Onboarding {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let area = ServersArea::get(cx);
        let demo = (Runtime::get(cx).source == Source::Demo && courier(cx).is_none()).then(|| {
            let machines = Rc::new(DemoMachines::new());

            provide(machines.clone(), cx);
            machines
        });
        let install = Install::get(cx);
        let catalog = Catalog::get(cx);
        let account = AccountArea::get(cx);
        let onboarding = cx.new(|cx| {
            cx.subscribe(&area, |onboarding: &mut Self, area, _: &ListChanged, cx| {
                onboarding.list_changed(&area, cx);
            })
            .detach();
            // Back closes once the machine changed, not on click: a refused install touched nothing.
            cx.observe(&install, |onboarding: &mut Self, install, cx| {
                let at_install = onboarding.machine.step == Some(Step::Install);

                if at_install && !onboarding.machine.installed && install.read(cx).touched() {
                    onboarding.send(Event::Touched, cx);
                }
            })
            .detach();
            cx.observe(&catalog, |onboarding: &mut Self, _, cx| {
                onboarding.note_draft(cx);
            })
            .detach();
            // While the platform does not confirm the usage right, every step holds where it is.
            cx.observe(&account, |onboarding: &mut Self, account, cx| {
                let held = account
                    .read(cx)
                    .state
                    .as_ref()
                    .is_some_and(|state| state.refusal.is_some());

                if held != onboarding.machine.frozen {
                    onboarding.send(
                        if held {
                            Event::UsageLost
                        } else {
                            Event::UsageBack
                        },
                        cx,
                    );
                }
            })
            .detach();

            Self {
                machine: CLOSED,
                recovering: false,
                inspection: Inspection::Idle,
                probes: HashMap::new(),
                hardening: Hardening::Idle,
                harden_steps: Vec::new(),
                delivery: Delivery::Idle,
                probing: None,
                harden_task: None,
                delivering: None,
                drafting: None,
                restoring: None,
                demo,
                sequence: 0,
            }
        });

        cx.set_global(Held(onboarding.clone()));
        onboarding
    }

    pub fn is_open(&self) -> bool {
        self.machine.step.is_some()
    }

    pub fn can_go_back(&self) -> bool {
        can_go_back(&self.machine)
    }

    /// The shelf holds an onboarding of this server that did not reach its end.
    pub fn unfinished(server_id: &str, cx: &App) -> bool {
        saved(cx).is_some_and(|(step, saved, _, _)| {
            saved.as_deref() == Some(server_id) && step != Step::Done
        })
    }

    pub fn send(&mut self, event: Event, cx: &mut Context<Self>) {
        let moved = transition(&self.machine, event);

        self.machine = moved.state;

        for effect in moved.effects {
            self.run(effect, cx);
        }

        cx.notify();
    }

    pub fn open(&mut self, cx: &mut Context<Self>) {
        self.start_over(Event::Open, cx);
    }

    pub fn begin(&mut self, server_id: &str, cx: &mut Context<Self>) {
        self.start_over(
            Event::Begin {
                server_id: server_id.to_owned(),
            },
            cx,
        );
    }

    pub fn secure(&mut self, server_id: &str, cx: &mut Context<Self>) {
        self.start_over(
            Event::Secure {
                server_id: server_id.to_owned(),
            },
            cx,
        );
    }

    fn start_over(&mut self, event: Event, cx: &mut Context<Self>) {
        self.sequence += 1;
        self.delivery = Delivery::Idle;
        self.delivering = None;
        self.send(event, cx);
    }

    /// Before the catalogue nothing was chosen, and those screens read the machine themselves.
    pub fn resume(&mut self, cx: &mut Context<Self>) {
        let Some((step, server_id, installed, restored)) = saved(cx) else {
            return;
        };

        if step == Step::Done {
            return;
        }

        if let Some(id) = &server_id
            && ServersArea::get(cx).read(cx).server(id).is_none()
        {
            remember(cx, [(SHELF, Value::Null)]);
            return;
        }

        self.sequence += 1;
        self.send(
            Event::Resume {
                step,
                server_id: server_id.clone(),
                installed,
                restored,
            },
            cx,
        );

        let past_install = step == Step::Harden || step == Step::Data || step == Step::Done;
        let before_catalog = Step::ALL.iter().position(|one| *one == step)
            < Step::ALL.iter().position(|one| *one == Step::Catalog);

        if server_id.is_none() || before_catalog || past_install {
            return;
        }

        self.recovering = true;

        let probing = self.probing.as_ref().map(|(_, task)| task.clone());

        cx.spawn(async move |this, cx| {
            if let Some(probing) = probing {
                probing.await;
            }

            let _ = this.update(cx, |onboarding, cx| {
                onboarding.recovering = false;
                onboarding.recovered(cx);
            });
        })
        .detach();
    }

    /// Past the install the choice has become the machine; before it, the report says what is left.
    fn recovered(&mut self, cx: &mut Context<Self>) {
        let probe = self
            .machine
            .server_id
            .as_ref()
            .and_then(|id| self.probes.get(id));

        match probe {
            None => self.send(
                Event::ResumeAt {
                    step: Step::Inspection,
                    remaining: Vec::new(),
                },
                cx,
            ),
            Some(probe) if probe.agent_version.is_none() => self.send(
                Event::ResumeAt {
                    step: Step::Agent,
                    remaining: Vec::new(),
                },
                cx,
            ),
            Some(probe) => {
                let probe = probe.clone();

                self.restore_draft(probe, cx);
            }
        }
    }

    /// The catalogue read again from the machine, then the shelved choice laid over it.
    fn restore_draft(&mut self, probe: ProbeResult, cx: &mut Context<Self>) {
        let Some(server_id) = self.machine.server_id.clone() else {
            return;
        };

        let shelf = recall(cx, SHELF).unwrap_or(Value::Null);
        let selected: Vec<String> =
            serde_json::from_value(shelf["selected"].clone()).unwrap_or_default();
        let values: Values = serde_json::from_value(shelf["values"].clone()).unwrap_or_default();
        let installed = probe.installed_modules.clone();
        let catalog = Catalog::get(cx);

        self.recovering = true;
        catalog.update(cx, |catalog, cx| {
            catalog.load(&server_id, installed.clone(), Some(probe), cx)
        });

        self.restoring = Some(cx.observe(&catalog, move |onboarding, catalog, cx| {
            if matches!(catalog.read(cx).catalog, Some(Load::Loading) | None) {
                return;
            }

            onboarding.restoring = None;
            onboarding.recovering = false;

            if catalog.read(cx).view().is_some() {
                catalog.update(cx, |catalog, cx| {
                    catalog.restore(&selected, values.clone(), cx)
                });

                if onboarding.machine.step == Some(Step::Install) {
                    onboarding.settle(&selected, &installed, cx);
                }
            }

            cx.notify();
        }));
        cx.notify();
    }

    /// An install cut mid-run writes no report, so the probe is the only account of what is left.
    fn settle(&mut self, selected: &[String], installed: &[String], cx: &mut Context<Self>) {
        let catalog = Catalog::get(cx).read(cx);
        let left = restored(catalog.modules(), selected, installed);

        if left.is_empty() {
            if let Some(server_id) = self.machine.server_id.clone() {
                Install::get(cx).update(cx, |install, cx| install.follow(&server_id, cx));
            }

            return;
        }

        // The vault left with the app, so a secret-carrying module goes back through the configuration.
        let asks = left.iter().any(|id| {
            catalog
                .module(id)
                .is_some_and(|module| module.carries_secret())
        });

        self.send(
            Event::ResumeAt {
                step: if asks { Step::Config } else { Step::Install },
                remaining: left,
            },
            cx,
        );
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        self.send(Event::Back, cx);
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.send(Event::Close, cx);
    }

    /// The draft as it changed, written once the typing pauses.
    fn note_draft(&mut self, cx: &mut Context<Self>) {
        if !self.is_open() || self.drafting.is_some() {
            return;
        }

        let server_id = self.machine.server_id.clone();

        if own_draft(server_id.as_deref(), cx).is_none() {
            return;
        }

        self.drafting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DRAFT_PAUSE).await;

            let _ = this.update(cx, |onboarding, cx| {
                onboarding.drafting = None;
                onboarding.persist(cx);
            });
        }));
    }

    /// The configuration is answered: a fresh run starts from the choice.
    pub fn configured(&mut self, cx: &mut Context<Self>) {
        Install::get(cx).update(cx, |install, cx| install.reset(cx));
        self.send(Event::Configured, cx);
    }

    /// A module that carried a secret goes back through the configuration: the vault was emptied after the run.
    pub fn replay(&mut self, module: &str, cx: &mut Context<Self>) {
        let carries = Catalog::get(cx)
            .read(cx)
            .module(module)
            .is_some_and(|manifest| manifest.carries_secret());

        self.send(
            Event::Replay {
                module_id: module.to_owned(),
                carries_secret: carries,
            },
            cx,
        );

        if !carries {
            self.replay_now(module, cx);
        }
    }

    /// The secret was typed again: back to the install, which runs that module alone.
    pub fn confirm_replay(&mut self, module: &str, cx: &mut Context<Self>) {
        self.send(Event::ReplayConfigured, cx);
        self.replay_now(module, cx);
    }

    fn replay_now(&mut self, module: &str, cx: &mut Context<Self>) {
        let Some(server_id) = self.machine.server_id.clone() else {
            return;
        };

        let values = Catalog::get(cx)
            .read(cx)
            .config()
            .get(module)
            .cloned()
            .unwrap_or_else(|| json!({}));
        let config = serde_json::Map::from_iter([(module.to_owned(), values)]);

        Install::get(cx).update(cx, |install, cx| {
            install.replay(&server_id, module, Some(config), cx)
        });
    }

    fn list_changed(&mut self, area: &Entity<ServersArea>, cx: &mut Context<Self>) {
        if matches!(self.machine.step, None | Some(Step::Server)) {
            return;
        }

        let gone = self
            .machine
            .server_id
            .as_ref()
            .is_none_or(|id| area.read(cx).server(id).is_none());

        if gone {
            self.send(Event::ServerLost, cx);
        }
    }

    fn persist(&self, cx: &mut App) {
        let Some(step) = self.machine.step else {
            return;
        };

        let carried = recall(cx, SHELF).unwrap_or(Value::Null);
        let draft = |key: &str| carried.get(key).cloned().unwrap_or(Value::Null);
        let (selected, values) = own_draft(self.machine.server_id.as_deref(), cx)
            .unwrap_or_else(|| (draft("selected"), draft("values")));
        let shelf = json!({
            "serverId": self.machine.server_id,
            "step": step.slug(),
            "installed": self.machine.installed,
            "selected": selected,
            "values": values,
            "restored": draft("restored"),
        });

        remember(cx, [(SHELF, shelf)]);
    }

    fn run(&mut self, effect: Effect, cx: &mut Context<Self>) {
        match effect {
            Effect::Persist => self.persist(cx),
            Effect::Forget => remember(cx, [(SHELF, Value::Null)]),
            Effect::Inspect { server_id } => self.inspect(&server_id, cx),
            Effect::StartHarden { server_id } => {
                if !self.hardening_runs(&server_id) {
                    self.harden(&server_id, cx);
                }
            }
            Effect::SendAgent { .. } => self.send_agent(cx),
            Effect::StartInstall { server_id, modules } => start_install(&server_id, modules, cx),
            Effect::ListBackups => self.list_backups(cx),
            Effect::AbortRestore { server_id } => {
                if let Some(restores) = restores(cx) {
                    restores.abort(&server_id, cx);
                }
            }
            Effect::ReloadFleet => Fleet::get(cx).update(cx, |fleet, cx| fleet.read(cx)),
            Effect::PlatformSync { .. } => {
                log::info!("onboarding: {effect:?} waits on the platform sync service");
            }
        }
    }

    /// A second ask for the same machine waits on the probe under way.
    pub fn inspect(&mut self, server_id: &str, cx: &mut Context<Self>) {
        if self
            .probing
            .as_ref()
            .is_some_and(|(running, _)| running == server_id)
        {
            return;
        }

        let client = Runtime::client(cx);
        let reach = self.reach(server_id, &client, cx);
        let id = server_id.to_owned();

        self.inspection = Inspection::Running {
            server_id: id.clone(),
        };

        let task = cx.spawn(async move |this, cx| {
            let answer = probe(&client, &id, reach, cx).await;

            let _ = this.update(cx, |onboarding, cx| onboarding.probed(&id, answer, cx));
        });

        self.probing = Some((server_id.to_owned(), task.shared()));
        cx.notify();
    }

    fn probed(
        &mut self,
        server_id: &str,
        answer: Result<ProbeResult, ProbeRefusal>,
        cx: &mut Context<Self>,
    ) {
        if let Ok(probe) = &answer {
            self.probes.insert(server_id.to_owned(), probe.clone());
        }

        // The screen moved on: the report is kept but paints nothing now.
        if self
            .probing
            .as_ref()
            .is_some_and(|(running, _)| running == server_id)
        {
            self.probing = None;
            self.inspection = match answer {
                Ok(probe) => Inspection::Done {
                    server_id: server_id.to_owned(),
                    probe,
                },
                Err(refusal) => Inspection::Failed {
                    server_id: server_id.to_owned(),
                    refusal,
                },
            };
        }

        cx.notify();
    }

    /// No restore laid by the backups lot offers no backup: the restore step is never planned.
    fn list_backups(&mut self, cx: &mut Context<Self>) {
        let Some(restores) = restores(cx) else {
            return;
        };

        let listed = restores.list(cx);
        let sequence = self.sequence;

        cx.spawn(async move |this, cx| {
            let any = listed.await.is_ok_and(|backups| !backups.is_empty());

            let _ = this.update(cx, |onboarding, cx| {
                if onboarding.sequence == sequence {
                    onboarding.send(Event::BackupsListed { any }, cx);
                }
            });
        })
        .detach();
    }

    fn reach(&self, server_id: &str, client: &AgentClient, cx: &mut Context<Self>) -> Reach {
        if let Some(bare) = self.demo.as_ref().and_then(|demo| demo.bare(server_id)) {
            return Reach::Bare(bare);
        }

        // The demo's other machines answer as agents: no ssh ever leaves for their addresses.
        if client.session(server_id).is_some() || Runtime::get(cx).source == Source::Demo {
            return Reach::Agent;
        }

        Reach::Shell {
            ssh: Runtime::get(cx).ssh.clone(),
            args: ServersArea::get(cx).read(cx).ssh_args(server_id),
        }
    }

    /// A bare server has no catalogue yet: the binary goes first, then the agent enrols itself.
    pub fn send_agent(&mut self, cx: &mut Context<Self>) {
        let Some(server_id) = self.machine.server_id.clone() else {
            return;
        };

        if matches!(self.delivery, Delivery::Sending(_)) {
            return;
        }

        let Some(courier) = courier(cx) else {
            self.delivery = Delivery::Failed(CallError::Refused(Refusal::Unopened));
            cx.notify();
            return;
        };

        let (phases, mut heard) = unbounded::<SendPhase>();
        let sent = courier.send(&server_id, phases, cx);
        let sequence = self.sequence;

        self.delivery = Delivery::Sending(SendPhase::Reading);
        self.delivering = Some(cx.spawn(async move |this, cx| {
            while let Some(phase) = heard.next().await {
                let _ = this.update(cx, |onboarding, cx| {
                    if matches!(onboarding.delivery, Delivery::Sending(_)) {
                        onboarding.delivery = Delivery::Sending(phase);
                        cx.notify();
                    }
                });
            }

            let answer = sent.await;

            let _ = this.update(cx, |onboarding, cx| {
                if onboarding.sequence != sequence {
                    return;
                }

                onboarding.delivery = match answer {
                    Ok(delivered) => Delivery::Sent(delivered),
                    Err(error) => Delivery::Failed(error),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn hardening_runs(&self, server_id: &str) -> bool {
        matches!(
            &self.hardening,
            Hardening::Queued { server_id: id }
                | Hardening::Running { server_id: id }
                | Hardening::Switching { server_id: id, .. }
                if id == server_id
        )
    }

    pub fn harden(&mut self, server_id: &str, cx: &mut Context<Self>) {
        let deps = AppHarden {
            client: Runtime::client(cx),
            area: ServersArea::get(cx).downgrade(),
            cx: cx.to_async(),
        };
        let this = cx.entity().downgrade();
        let id = server_id.to_owned();

        self.hardening = Hardening::Running {
            server_id: id.clone(),
        };
        self.harden_steps.clear();

        self.harden_task = Some(cx.spawn(async move |_, cx| {
            let updates = updates_of(this.clone(), id.clone(), cx.clone());
            let answer = run_securing(&id, updates, &deps).await;

            let _ = this.update(cx, |onboarding, cx| {
                onboarding.hardening = match answer {
                    Ok(outcome) => Hardening::Done {
                        server_id: id,
                        outcome,
                    },
                    Err(error) => Hardening::Failed {
                        server_id: id,
                        error,
                    },
                };
                cx.notify();
            });
        }));
        cx.notify();
    }
}

/// Other screens share the catalogue: a read for another server must not erase the shelved draft.
fn own_draft(server_id: Option<&str>, cx: &mut App) -> Option<(Value, Value)> {
    let server_id = server_id?;
    let catalog = Catalog::get(cx).read(cx);

    if !catalog.holds(server_id) {
        return None;
    }

    let values = serde_json::to_value(&catalog.values).unwrap_or(Value::Null);

    Some((json!(catalog.selected), values))
}

/// What is owed after a resume, else the catalogue's choice; a run already under way is left alone.
fn start_install(server_id: &str, owed: Vec<String>, cx: &mut App) {
    let install = Install::get(cx);

    if !matches!(install.read(cx).state, InstallState::Idle) {
        return;
    }

    let catalog = Catalog::get(cx).read(cx);
    let asked = if owed.is_empty() {
        catalog.selected.clone()
    } else {
        owed
    };

    if asked.is_empty() {
        return;
    }

    let config = catalog.config();
    let defer = catalog
        .deferred
        .iter()
        .filter(|one| asked.contains(one))
        .cloned()
        .collect();

    install.update(cx, |install, cx| {
        install.start(server_id, asked, config, defer, cx)
    });
}

/// How a machine is asked for its report: its agent, the probe script over SSH, or the demo's bare machine.
enum Reach {
    Agent,
    Shell {
        ssh: PathBuf,
        args: Option<Vec<String>>,
    },
    Bare(ProbeResult),
}

async fn probe(
    client: &Arc<AgentClient>,
    server_id: &str,
    reach: Reach,
    cx: &mut AsyncApp,
) -> Result<ProbeResult, ProbeRefusal> {
    let (ssh, args) = match reach {
        Reach::Agent => {
            return client
                .call::<ProbeResult>(server_id, "probe", json!({}), Call::new())
                .await
                .map_err(ProbeRefusal::Call);
        }
        Reach::Bare(probe) => return Ok(probe),
        Reach::Shell { ssh, args } => (ssh, args),
    };

    let Some(args) = args else {
        return Err(ProbeRefusal::Call(CallError::Refused(
            Refusal::UnknownServer,
        )));
    };

    cx.background_executor()
        .spawn(async move { run_shell_probe(&ssh, &args, PROBE_SCRIPT, PROBE_TIMEOUT) })
        .await
        .map(|probe| judged_for_app(probe, env!("CARGO_PKG_VERSION")))
        .map_err(ProbeRefusal::Shell)
}

fn updates_of(
    this: WeakEntity<Onboarding>,
    server_id: String,
    cx: AsyncApp,
) -> impl FnMut(HardenUpdate) + Clone + Send + 'static {
    let (sender, mut heard) = futures::channel::mpsc::unbounded::<HardenUpdate>();

    cx.spawn(async move |cx| {
        use futures::StreamExt;

        while let Some(update) = heard.next().await {
            let server_id = server_id.clone();

            let _ = this.update(cx, |onboarding, cx| {
                // The answer may land before the last updates: a settled hardening keeps its verdict.
                let settled = matches!(
                    onboarding.hardening,
                    Hardening::Done { .. } | Hardening::Failed { .. }
                );

                match update {
                    HardenUpdate::Queued | HardenUpdate::Switching(_) if settled => return,
                    HardenUpdate::Queued => onboarding.hardening = Hardening::Queued { server_id },
                    HardenUpdate::Switching(user) => {
                        onboarding.hardening = Hardening::Switching { server_id, user };
                    }
                    // Hardening steps carry no module name, so one is lent to reuse the install's step reader.
                    HardenUpdate::Event(mut event) => {
                        event.fields.insert("module".into(), json!("harden"));

                        let Some((_, entry)) = step_of(&event, Instant::now()) else {
                            return;
                        };

                        if matches!(onboarding.hardening, Hardening::Queued { .. }) {
                            onboarding.hardening = Hardening::Running { server_id };
                        }

                        onboarding.harden_steps =
                            with_step(std::mem::take(&mut onboarding.harden_steps), entry);
                    }
                }

                cx.notify();
            });
        }
    })
    .detach();

    move |update| {
        let _ = sender.unbounded_send(update);
    }
}

/// The agent through the app's one client, and the account written into this computer's list.
struct AppHarden {
    client: Arc<AgentClient>,
    area: WeakEntity<ServersArea>,
    cx: AsyncApp,
}

impl HardenDeps for AppHarden {
    async fn harden(
        &self,
        server: &str,
        on_update: impl FnMut(AgentEvent) + Send + 'static,
        on_queued: impl FnOnce() + Send + 'static,
    ) -> Result<HardenResult, CallError> {
        let params = HardenParams {
            user: HARDEN_USER.to_owned(),
        };
        let call = Call::new().on_event(on_update).on_queued(on_queued);

        self.client
            .call::<HardenResult>(server, "harden", params, call)
            .await
    }

    async fn sudo(
        &self,
        server: &str,
        on_event: impl FnMut(AgentEvent) + Send + 'static,
    ) -> Result<Secured, SudoRefused> {
        self.cx
            .clone()
            .update(|cx| secure(server, on_event, cx))
            .await
    }

    async fn ping(&self, server: &str) -> Result<(), CallError> {
        self.client
            .call::<Value>(server, "ping", json!({}), Call::new())
            .await
            .map(drop)
    }

    fn switch_user(&self, server: &str, user: &str) -> Option<String> {
        self.area
            .update(&mut self.cx.clone(), |area, cx| {
                area.with_account(server, user, cx)
            })
            .ok()
            .flatten()
    }

    fn close(&self, server: &str) {
        self.client.close(server);
    }

    fn user(&self, server: &str) -> Option<String> {
        self.area
            .read_with(&self.cx, |area, _| {
                area.server(server).map(|server| server.user.clone())
            })
            .ok()
            .flatten()
    }

    async fn sleep(&self, pause: Duration) {
        self.cx.background_executor().timer(pause).await;
    }
}
