use std::collections::HashMap;
use std::time::{Duration, Instant};

use agent_client::{Call, CallError};
use contract::{Project, SnapshotResult};
use gpui::{App, AppContext, Context, Entity, Global, Subscription, Task};

use crate::runtime::Runtime;
use crate::stores::account::AccountArea;
use crate::stores::navigation::Navigation;
use crate::stores::servers::{Servers, Switched};

/// What the shell reads every three seconds on the beat channel.
const BEAT: Duration = Duration::from_secs(3);

pub enum Reading {
    Waiting,
    Read {
        snapshot: Box<SnapshotResult>,
        at: Instant,
        /// The last read failed: what is shown is the previous one.
        stale: Option<CallError>,
    },
    Failed(CallError),
}

impl Reading {
    pub fn snapshot(&self) -> Option<&SnapshotResult> {
        match self {
            Self::Read { snapshot, .. } => Some(snapshot),
            Self::Waiting | Self::Failed(_) => None,
        }
    }
}

/// The app's one model of a server: what its agent last said. Nothing here is guessed between two readings.
pub struct Snapshot {
    readings: HashMap<String, Reading>,
    beat: Option<Task<()>>,
    /// The account gate as last seen: closed, no server is read.
    open: bool,
    _switched: Subscription,
    _gated: Subscription,
}

struct Held(Entity<Snapshot>);

impl Global for Held {}

impl Snapshot {
    pub fn init(cx: &mut App) {
        let servers = Servers::get(cx);
        let account = AccountArea::get(cx);
        let snapshot = cx.new(|cx| {
            let switched = cx.subscribe(&servers, |snapshot: &mut Self, _, _: &Switched, cx| {
                snapshot.reread(cx);
            });
            let gated = cx.observe(&account, |snapshot: &mut Self, _, cx| {
                snapshot.follow_gate(cx)
            });
            let mut snapshot = Self {
                readings: HashMap::new(),
                beat: None,
                open: AccountArea::open(cx),
                _switched: switched,
                _gated: gated,
            };

            snapshot.reread(cx);
            snapshot
        });

        cx.set_global(Held(snapshot));
    }

    pub fn get(cx: &App) -> Entity<Self> {
        cx.global::<Held>().0.clone()
    }

    pub fn reading(&self, server: Option<&str>) -> &Reading {
        server
            .and_then(|server| self.readings.get(server))
            .unwrap_or(&Reading::Waiting)
    }

    pub fn of(&self, server: Option<&str>) -> Option<&SnapshotResult> {
        self.reading(server).snapshot()
    }

    pub fn projects(&self, server: Option<&str>) -> &[Project] {
        self.of(server)
            .map_or(&[], |snapshot| snapshot.projects.as_slice())
    }

    pub fn project(&self, server: Option<&str>, name: &str) -> Option<&Project> {
        self.projects(server)
            .iter()
            .find(|project| project.name == name)
    }

    /// The gate closing (a sign-out, a right withdrawn) forgets every reading and ends every channel; opening it
    /// starts the beat.
    fn follow_gate(&mut self, cx: &mut Context<Self>) {
        let open = AccountArea::open(cx);

        if open == self.open {
            return;
        }

        self.open = open;

        if open {
            log::info!("gate: open, the servers are read");
            self.reread(cx);
            return;
        }

        log::info!("gate: closed, the readings are forgotten and the channels closed");
        self.beat = None;
        self.readings.clear();
        Runtime::client(cx).close_all();
        cx.notify();
    }

    /// Read again now, after a gesture, rather than wait for the next beat; never behind the gate.
    pub fn reread(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            self.beat = None;
            return;
        }

        self.beat = Servers::get(cx)
            .read(cx)
            .active()
            .map(str::to_owned)
            .map(|server| self.beat_for(server, cx));
    }

    fn beat_for(&self, server: String, cx: &mut Context<Self>) -> Task<()> {
        let client = Runtime::client(cx);

        cx.spawn(async move |this, cx| {
            loop {
                let answer = client
                    .call::<SnapshotResult>(&server, "snapshot", (), Call::new().polled())
                    .await;

                let kept = this.update(cx, |this, cx| this.take(&server, answer, cx));

                if kept.is_err() {
                    return;
                }

                cx.background_executor().timer(BEAT).await;
            }
        })
    }

    #[cfg(test)]
    pub fn show(&mut self, server: &str, snapshot: SnapshotResult, cx: &mut Context<Self>) {
        self.beat = None;
        self.take(server, Ok(snapshot), cx);
    }

    fn take(
        &mut self,
        server: &str,
        answer: Result<SnapshotResult, CallError>,
        cx: &mut Context<Self>,
    ) {
        let previous = self.readings.remove(server);
        let reading = match (answer, previous) {
            (Ok(snapshot), _) => Reading::Read {
                snapshot: Box::new(snapshot),
                at: Instant::now(),
                stale: None,
            },
            (Err(error), Some(Reading::Read { snapshot, at, .. })) => Reading::Read {
                snapshot,
                at,
                stale: Some(error),
            },
            (Err(error), _) => Reading::Failed(error),
        };

        let names: Option<Vec<String>> = reading.snapshot().map(|snapshot| {
            snapshot
                .projects
                .iter()
                .map(|project| project.name.clone())
                .collect()
        });

        self.readings.insert(server.to_owned(), reading);

        let active = Servers::get(cx).read(cx).active() == Some(server);

        if let Some(names) = names.filter(|_| active) {
            Navigation::get(cx).update(cx, |navigation, cx| navigation.settle(&names, cx));
        }

        cx.notify();
    }
}
