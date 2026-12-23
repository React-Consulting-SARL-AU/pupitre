use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

use agent_client::{Call, CallError, Refusal};
use contract::{Project, SnapshotResult};
use gpui::{App, AppContext, Context, Entity, Global, Subscription, Task};

use crate::runtime::Runtime;
use crate::stores::account::AccountArea;
use crate::stores::machine_history::MachineHistory;
use crate::stores::navigation::Navigation;
use crate::stores::restarts::Restarts;
use crate::stores::servers::{Servers, Switched};

/// What the shell reads every three seconds on the beat channel.
const BEAT: Duration = Duration::from_secs(3);

/// With no window to watch it: long enough for the channel to close in between, short enough for the tray.
const UNWATCHED_BEAT: Duration = Duration::from_secs(5 * 60);

/// A read that failed with no window open is tried again sooner than the next one.
const RETRY: Duration = Duration::from_secs(60);

/// A tray opened again right away does not read again.
const JUST_READ: Duration = Duration::from_secs(5);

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
    histories: HashMap<String, MachineHistory>,
    /// A window is open: the beat keeps its pace. In the tray it slows down.
    watched: bool,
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
                histories: HashMap::new(),
                watched: true,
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

    pub fn history(&self, server: Option<&str>) -> Option<&MachineHistory> {
        self.histories.get(server?)
    }

    /// The last read of this server failed: what is held of it dates from before.
    pub fn is_stale(&self, server: Option<&str>) -> bool {
        matches!(self.reading(server), Reading::Read { stale: Some(_), .. })
    }

    pub fn watched(&self) -> bool {
        self.watched
    }

    /// Whether a window shows what is read: it sets the beat's pace, and reads at once when it changes.
    pub fn set_watched(&mut self, watched: bool, cx: &mut Context<Self>) {
        if self.watched != watched {
            self.watched = watched;
            self.reread(cx);
        }
    }

    /// The tray is being opened: its figures are read again unless they just were.
    pub fn freshen(&mut self, cx: &mut Context<Self>) {
        let active = Servers::get(cx).read(cx).active().map(str::to_owned);
        let fresh = self
            .history(active.as_deref())
            .and_then(|history| history.last())
            .and_then(|last| last.at.elapsed().ok())
            .is_some_and(|age| age < JUST_READ);

        if !fresh {
            self.reread(cx);
        }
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
        self.histories.clear();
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
            .filter(|server| !Restarts::restarting(server, cx))
            .map(str::to_owned)
            .map(|server| self.beat_for(server, cx));
    }

    /// The server restarts on our request: what was read of it no longer holds, and the restart does the reading.
    pub fn forget(&mut self, server: &str, cx: &mut Context<Self>) {
        self.readings.remove(server);
        self.reread(cx);
        cx.notify();
    }

    pub fn receive(&mut self, server: &str, snapshot: SnapshotResult, cx: &mut Context<Self>) {
        self.take(server, Ok(snapshot), cx);
    }

    fn beat_for(&self, server: String, cx: &mut Context<Self>) -> Task<()> {
        let client = Runtime::client(cx);
        let pace = if self.watched { BEAT } else { UNWATCHED_BEAT };

        cx.spawn(async move |this, cx| {
            loop {
                let answer = client
                    .call::<SnapshotResult>(&server, "snapshot", (), Call::new().polled())
                    .await;
                let next = if answer.is_err() {
                    pace.min(RETRY)
                } else {
                    pace
                };

                let kept = this.update(cx, |this, cx| this.take(&server, answer, cx));

                if kept.is_err() {
                    return;
                }

                cx.background_executor().timer(next).await;
            }
        })
    }

    #[cfg(test)]
    pub fn show(&mut self, server: &str, snapshot: SnapshotResult, cx: &mut Context<Self>) {
        self.beat = None;
        self.take(server, Ok(snapshot), cx);
    }

    #[cfg(test)]
    pub fn remember(&mut self, server: &str, history: MachineHistory, cx: &mut Context<Self>) {
        self.histories.insert(server.to_owned(), history);
        cx.notify();
    }

    pub(crate) fn take(
        &mut self,
        server: &str,
        answer: Result<SnapshotResult, CallError>,
        cx: &mut Context<Self>,
    ) {
        if let Ok(snapshot) = &answer {
            self.histories
                .entry(server.to_owned())
                .or_default()
                .push(SystemTime::now(), &snapshot.machine);
        }

        // Closed by the app itself (an update, the hardening, a new sudo password): the next beat reopens it.
        let expected = matches!(&answer, Err(CallError::Refused(Refusal::Closed)))
            && self.of(Some(server)).is_some();

        if expected || (answer.is_err() && Restarts::silences(server, cx)) {
            return;
        }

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
