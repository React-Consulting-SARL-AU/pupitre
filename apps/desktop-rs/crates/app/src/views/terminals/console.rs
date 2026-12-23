use std::collections::HashMap;
use std::time::{Duration, Instant};

use agent_client::{Call, CallError};
use contract::commands::follow_ran_its_course;
use contract::{ProcessState, ProjectLogsParams, ProjectLogsResult};
use futures::StreamExt;
use futures::channel::mpsc;
use futures::future::{Either, select};
use gpui::{App, AppContext, Context, Entity, Global, Subscription, Task};
use terminal::ConsoleKind;
use terminal::run::{Refused, attach_process};
use terminal::settings::TerminalSettings;
use terminal::shortcuts::Shortcut;
use terminal::tab::{Status, TabEvent, TabSpec, TerminalTab};

use crate::runtime::Runtime;
use crate::stores::snapshot::Snapshot;
use crate::views::terminals::store::Terminals;

/// The disk journal is all there is to show for these refusals; any other one is a failure to say.
const JOURNAL_INSTEAD: [&str; 2] = ["project_not_found", "unknown_command"];
const JOURNAL_TAIL: i64 = 400;
/// A restart closes the window then opens the next: attached in between, the view would find nothing.
pub const REATTACH: Duration = Duration::from_millis(700);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConsoleTarget {
    pub server: String,
    pub project: String,
    pub process: String,
}

impl ConsoleTarget {
    pub fn id(&self) -> String {
        format!("console-{}-{}-{}", self.server, self.project, self.process)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConsoleState {
    Opening,
    Live,
    /// No window to watch, or an agent that cannot show one: the journal on disk stands in.
    Journal(CallError),
    Failed(CallError),
}

struct Held {
    target: ConsoleTarget,
    tab: Entity<TerminalTab>,
    state: ConsoleState,
    generation: u64,
    input: bool,
    seen: Option<ProcessState>,
    work: Option<Task<()>>,
    _events: Subscription,
}

/// The process's own tmux window, live and read only until the reader asks to type into it.
#[derive(Default)]
pub struct Consoles {
    held: HashMap<String, Held>,
    chosen: HashMap<(String, String), String>,
    _snapshot: Option<Subscription>,
}

struct Shared(Entity<Consoles>);

impl Global for Shared {}

fn process_state(target: &ConsoleTarget, cx: &App) -> Option<ProcessState> {
    Snapshot::get(cx)
        .read(cx)
        .project(Some(&target.server), &target.project)?
        .processes
        .iter()
        .find(|process| process.id == target.process)
        .map(|process| process.state)
}

impl Consoles {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(shared) = cx.try_global::<Shared>() {
            return shared.0.clone();
        }

        let consoles = cx.new(|cx| {
            let snapshot = cx.observe(&Snapshot::get(cx), |consoles: &mut Self, _, cx| {
                consoles.process_moved(cx)
            });

            Self {
                held: HashMap::new(),
                chosen: HashMap::new(),
                _snapshot: Some(snapshot),
            }
        });

        cx.set_global(Shared(consoles.clone()));
        consoles
    }

    /// The process a project's Console shows; the main one until the reader picks another.
    pub fn chosen(&self, server: &str, project: &str) -> Option<&str> {
        self.chosen
            .get(&(server.to_owned(), project.to_owned()))
            .map(String::as_str)
    }

    /// Another process's window replaces the first, which is let go.
    pub fn choose(&mut self, server: &str, project: &str, process: &str, cx: &mut Context<Self>) {
        let key = (server.to_owned(), project.to_owned());
        let previous = self.chosen.insert(key, process.to_owned());

        if let Some(previous) = previous.filter(|previous| previous != process) {
            let leaving = ConsoleTarget {
                server: server.to_owned(),
                project: project.to_owned(),
                process: previous,
            };

            self.close(&leaving.id(), cx);
        }

        cx.notify();
    }

    /// A project gone from the server: one made later under its name starts from its own console.
    pub fn forget(&mut self, server: &str, project: &str, cx: &mut Context<Self>) {
        self.chosen.remove(&(server.to_owned(), project.to_owned()));

        let gone: Vec<String> = self
            .held
            .iter()
            .filter(|(_, held)| held.target.server == server && held.target.project == project)
            .map(|(id, _)| id.clone())
            .collect();

        for id in gone {
            self.close(&id, cx);
        }
    }

    pub fn tab(&self, id: &str) -> Option<&Entity<TerminalTab>> {
        self.held.get(id).map(|held| &held.tab)
    }

    pub fn state(&self, id: &str) -> Option<&ConsoleState> {
        self.held.get(id).map(|held| &held.state)
    }

    pub fn input(&self, id: &str) -> bool {
        self.held.get(id).is_some_and(|held| held.input)
    }

    /// Opens the console once; a second call shows the same one.
    pub fn open(&mut self, target: ConsoleTarget, cx: &mut Context<Self>) -> String {
        let id = target.id();

        if self.held.contains_key(&id) {
            return id;
        }

        let spec = TabSpec {
            id: id.clone(),
            server: target.server.clone(),
            kind: ConsoleKind::Process,
            project: Some(target.project.clone()),
        };
        let launcher = Terminals::launcher(cx);
        let settings = Terminals::get(cx).read(cx).settings();
        let tab = cx.new(|cx| TerminalTab::new(spec, launcher, settings, cx));
        let watched = id.clone();
        let events = cx.subscribe(
            &tab,
            move |consoles, tab, event: &TabEvent, cx| match event {
                TabEvent::Status(Status::Ended { .. }) => consoles.ended(&watched, cx),
                TabEvent::Shortcut(Shortcut::Search) => {
                    let view = tab.read(cx).view().clone();

                    Terminals::get(cx)
                        .update(cx, |store, cx| store.toggle_search(&watched, view, cx));
                }
                _ => {}
            },
        );

        self.held.insert(
            id.clone(),
            Held {
                seen: process_state(&target, cx),
                target,
                tab,
                state: ConsoleState::Opening,
                generation: 0,
                input: false,
                work: None,
                _events: events,
            },
        );
        self.start(&id, cx);

        id
    }

    pub fn apply_settings(&mut self, settings: TerminalSettings, cx: &mut Context<Self>) {
        for held in self.held.values() {
            held.tab
                .update(cx, |tab, cx| tab.set_settings(settings, cx));
        }
    }

    pub fn retry(&mut self, id: &str, cx: &mut Context<Self>) {
        self.start(id, cx);
    }

    pub fn close(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(held) = self.held.remove(id) {
            held.tab.update(cx, |tab, cx| tab.close(false, cx));
        }

        cx.notify();
    }

    /// The server restarts: a console opens again on its process once its page shows it.
    pub fn release(&mut self, server: &str, cx: &mut Context<Self>) {
        let held: Vec<String> = self
            .held
            .iter()
            .filter(|(_, held)| held.target.server == server)
            .map(|(id, _)| id.clone())
            .collect();

        for id in held {
            self.close(&id, cx);
        }
    }

    pub fn set_input(&mut self, id: &str, allowed: bool, cx: &mut Context<Self>) {
        let Some(held) = self.held.get_mut(id) else {
            return;
        };

        held.input = allowed;

        let view = held.tab.read(cx).view().clone();

        view.update(cx, |view, _| view.set_read_only(!allowed));
        cx.notify();
    }

    /// A screen test has no server to attach to: the console is shown live on what the test feeds it.
    #[cfg(test)]
    pub fn show_live(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(held) = self.held.get_mut(id) {
            held.generation += 1;
            held.work = None;
            held.state = ConsoleState::Live;
            cx.notify();
        }
    }

    fn settle(&mut self, id: &str, generation: u64, state: ConsoleState, cx: &mut Context<Self>) {
        if let Some(held) = self
            .held
            .get_mut(id)
            .filter(|held| held.generation == generation)
        {
            held.state = state;
            cx.notify();
        }
    }

    fn start(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(held) = self.held.get_mut(id) else {
            return;
        };

        held.generation += 1;
        held.state = ConsoleState::Opening;
        held.tab.update(cx, |tab, cx| tab.begin(cx));

        let generation = held.generation;
        let target = held.target.clone();
        let client = Runtime::client(cx);
        let id = id.to_owned();

        held.work = Some(cx.spawn(async move |consoles, cx| {
            let attached =
                attach_process(&client, &target.server, &target.project, &target.process).await;

            consoles
                .update(cx, |consoles, cx| {
                    consoles.attached(&id, generation, attached, cx)
                })
                .ok();
        }));
        cx.notify();
    }

    fn attached(
        &mut self,
        id: &str,
        generation: u64,
        attached: Result<String, Refused>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self
            .held
            .get(id)
            .filter(|held| held.generation == generation)
            .map(|held| held.tab.clone())
        else {
            return;
        };

        let failure = match attached {
            Ok(tmux) => match tab.update(cx, |tab, cx| tab.attach(tmux, None, cx)) {
                Ok(()) => {
                    self.settle(id, generation, ConsoleState::Live, cx);

                    return;
                }
                Err(refusal) => CallError::Refused(refusal),
            },
            Err(Refused::Agent(error)) if JOURNAL_INSTEAD.contains(&error.code()) => {
                self.follow_journal(id, generation, error, cx);

                return;
            }
            Err(Refused::Agent(error)) => error,
            Err(other) => CallError::Shape {
                cmd: "project.attach".to_owned(),
                detail: other.to_string(),
            },
        };

        self.settle(id, generation, ConsoleState::Failed(failure), cx);
    }

    /// A journal line keeps the pane's own carriage return, but Pupitre's start and stop marks have none.
    fn follow_journal(
        &mut self,
        id: &str,
        generation: u64,
        why: CallError,
        cx: &mut Context<Self>,
    ) {
        let Some(held) = self.held.get_mut(id) else {
            return;
        };
        let view = held.tab.read(cx).view().clone();
        let target = held.target.clone();
        let client = Runtime::client(cx);
        let (sender, mut lines) = mpsc::unbounded::<String>();
        let params = ProjectLogsParams {
            name: target.project.clone(),
            process: target.process.clone(),
            lines: Some(JOURNAL_TAIL),
            follow: Some(true),
        };
        let console = id.to_owned();

        view.update(cx, |view, cx| view.feed(b"\x1bc", cx));

        let view = view.downgrade();

        held.state = ConsoleState::Journal(why);
        held.work = Some(cx.spawn(async move |consoles, cx| {
            let call = client.call::<ProjectLogsResult>(
                &target.server,
                "project.logs",
                params,
                Call::new().on_event(move |event| {
                    if let Some(line) = event.text("line") {
                        sender.unbounded_send(line.to_owned()).ok();
                    }
                }),
            );
            let shown = async {
                while let Some(first) = lines.next().await {
                    let mut chunk = format!("{first}\r\n");

                    while let Ok(line) = lines.try_recv() {
                        chunk.push_str(&line);
                        chunk.push_str("\r\n");
                    }

                    if view
                        .update(cx, |view, cx| view.feed(chunk.as_bytes(), cx))
                        .is_err()
                    {
                        return;
                    }
                }
            };

            let started = Instant::now();

            match select(Box::pin(call), Box::pin(shown)).await {
                Either::Left((Err(error), _)) => {
                    consoles
                        .update(cx, |consoles, cx| {
                            consoles.settle(&console, generation, ConsoleState::Failed(error), cx);
                        })
                        .ok();
                }
                Either::Left((Ok(_), _)) if follow_ran_its_course(started.elapsed()) => {
                    consoles
                        .update(cx, |consoles, cx| {
                            consoles.follow_again(&console, generation, cx);
                        })
                        .ok();
                }
                Either::Left(_) | Either::Right(_) => {}
            }
        }));
        cx.notify();
    }

    fn follow_again(&mut self, id: &str, generation: u64, cx: &mut Context<Self>) {
        let why = self
            .held
            .get(id)
            .filter(|held| held.generation == generation)
            .and_then(|held| match &held.state {
                ConsoleState::Journal(why) => Some(why.clone()),
                ConsoleState::Opening | ConsoleState::Live | ConsoleState::Failed(_) => None,
            });

        if let Some(why) = why {
            self.follow_journal(id, generation, why, cx);
        }
    }

    /// The view's session ended with its window: the process stopped, or restarted under a new one.
    fn ended(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(held) = self
            .held
            .get_mut(id)
            .filter(|held| held.state == ConsoleState::Live)
        else {
            return;
        };
        let generation = held.generation;
        let console = id.to_owned();

        held.work = Some(cx.spawn(async move |consoles, cx| {
            cx.background_executor().timer(REATTACH).await;
            consoles
                .update(cx, |consoles, cx| {
                    let current = consoles.held.get(&console).map(|held| held.generation);

                    if current == Some(generation) {
                        consoles.start(&console, cx);
                    }
                })
                .ok();
        }));
    }

    /// A stopped process shows its journal; the next run's window is what to come back to.
    fn process_moved(&mut self, cx: &mut Context<Self>) {
        let moved: Vec<String> = self
            .held
            .iter_mut()
            .filter_map(|(id, held)| {
                let now = process_state(&held.target, cx);
                let changed = now != held.seen;

                held.seen = now;
                (changed && matches!(held.state, ConsoleState::Journal(_))).then(|| id.clone())
            })
            .collect();

        for id in moved {
            self.start(&id, cx);
        }
    }
}
