use agent_client::{Call, CallError};
use contract::{ActionResult, ProjectTarget};
use gpui::{App, AppContext, Context, Entity, Global};
use serde_json::Value;

use crate::runtime::Runtime;
use crate::stores::pending::{Gestures, Pending};
use crate::stores::restarts;
pub use crate::stores::restarts::REBOOT;
use crate::stores::servers::{Servers, Switched};
use crate::stores::snapshot::Snapshot;

/// The agent's own word for every declared project at once.
pub const ALL: &str = "all";
pub const CLEAN: &str = "sessions.clean";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Up,
    Down,
    Restart,
}

impl Action {
    fn command(self) -> &'static str {
        match self {
            Self::Up => "project.up",
            Self::Down => "project.down",
            Self::Restart => "project.restart",
        }
    }
}

/// The dashboard's gestures (Electron's `snapshot` store `act`, `reboot`, `cleanSessions`): what it reads is the snapshot.
pub struct DashboardStore {
    pending: Pending,
    problem: Option<CallError>,
    /// What a removal left behind, once the project's own page is gone.
    warnings: Vec<String>,
}

struct Held(Entity<DashboardStore>);

impl Global for Held {}

impl Gestures for DashboardStore {
    fn pending(&mut self) -> &mut Pending {
        &mut self.pending
    }
}

impl DashboardStore {
    /// Made on the dashboard's first draw; another server starts it clean.
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let servers = Servers::get(cx);
        let store = cx.new(|cx| {
            cx.subscribe(&servers, |store: &mut Self, _, _: &Switched, cx| {
                store.problem = None;
                store.warnings.clear();
                cx.notify();
            })
            .detach();

            Self {
                pending: Pending::default(),
                problem: None,
                warnings: Vec::new(),
            }
        });

        cx.set_global(Held(store.clone()));
        store
    }

    pub fn is_pending(&self, key: &str) -> bool {
        self.pending.is(key)
    }

    /// One project's gesture, or every project's: any of them keeps the others' buttons waiting.
    pub fn busy(&self) -> bool {
        self.pending.any()
    }

    pub fn problem(&self) -> Option<&CallError> {
        self.problem.as_ref()
    }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn warn(&mut self, warnings: Vec<String>, cx: &mut Context<Self>) {
        self.warnings = warnings;
        cx.notify();
    }

    pub fn act(&mut self, action: Action, name: &str, cx: &mut Context<Self>) {
        let Some(server) = active(cx) else {
            return;
        };
        let client = Runtime::client(cx);
        let target = ProjectTarget {
            name: name.to_owned(),
            process: None,
        };
        let work = async move {
            client
                .call::<ActionResult>(&server, action.command(), target, Call::new())
                .await
        };

        self.problem = None;
        self.gesture(name.to_owned(), cx, work, |store, answer, cx| {
            store.problem = answer.err();
            Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
        });
    }

    pub fn clean_sessions(&mut self, cx: &mut Context<Self>) {
        self.run(CLEAN, cx);
    }

    /// Once accepted, the restart belongs to the whole app; only a refusal stays here.
    pub fn reboot(&mut self, cx: &mut Context<Self>) {
        let Some(server) = active(cx) else {
            return;
        };
        let asked = restarts::ask(&server, cx);

        self.problem = None;
        self.gesture(REBOOT, cx, asked, |store, answer, _| {
            store.problem = answer.err();
        });
    }

    fn run(&mut self, command: &'static str, cx: &mut Context<Self>) {
        let Some(server) = active(cx) else {
            return;
        };
        let client = Runtime::client(cx);
        let work = async move {
            client
                .call::<Value>(&server, command, (), Call::new())
                .await
        };

        self.problem = None;
        self.gesture(command, cx, work, |store, answer, cx| {
            store.problem = answer.err();
            Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
        });
    }
}

fn active(cx: &App) -> Option<String> {
    Servers::get(cx).read(cx).active().map(str::to_owned)
}
