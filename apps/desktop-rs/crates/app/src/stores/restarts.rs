//! The servers restarting because we asked: known to the whole app, so nothing reads the cut as a loss. A restart
//! ends on proof the machine booted after it was asked, never on a mere answer: the agent still answers for a few
//! seconds before it goes down.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use agent_client::{AgentClient, Call, CallError};
use contract::SnapshotResult;
use futures::future::{Either, select};
use gpui::{App, AppContext, Entity, Global, Task};
use serde_json::Value;

use crate::i18n::{fill, t};
use crate::runtime::Runtime;
use crate::stores::account::AccountArea;
use crate::stores::announcements::{Urgency, announce};
use crate::stores::channels::Channels;
use crate::stores::servers::Servers;
use crate::stores::snapshot::{Reading, Snapshot};
use crate::views::forwards::store::Forwards;
use crate::views::terminals::{Consoles, Terminals};

pub const REBOOT: &str = "reboot";
const PROBE: Duration = Duration::from_secs(2);
/// A machine that vanished answers nothing at all: past this the attempt is dropped and a fresh one made.
const PROBE_LIMIT: Duration = Duration::from_secs(8);
const PATIENCE: Duration = Duration::from_secs(240);
/// A server that never stopped answering by then did not restart.
const IGNORED_AFTER: Duration = Duration::from_secs(90);

pub struct Restart {
    pub since: Instant,
    /// The uptime last read before the restart was asked.
    uptime: Option<u64>,
    /// The server stopped answering: it is really going down.
    pub down: bool,
    /// Past the usual time: the screen says what to check.
    pub overdue: bool,
    patience_from: Instant,
    _watch: Option<Task<()>>,
}

#[derive(Default)]
pub struct Restarts {
    held: HashMap<String, Restart>,
    /// Asked, not answered yet: the connection may already drop.
    asking: HashSet<String>,
}

struct Held(Entity<Restarts>);

impl Global for Held {}

impl Restarts {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let restarts = cx.new(|_| Self::default());

        cx.set_global(Held(restarts.clone()));
        restarts
    }

    pub fn of(&self, server: &str) -> Option<&Restart> {
        self.held.get(server)
    }

    /// The server is restarting on our request.
    pub fn restarting(server: &str, cx: &App) -> bool {
        cx.try_global::<Held>()
            .is_some_and(|held| held.0.read(cx).held.contains_key(server))
    }

    /// A cut on this server is expected, so nobody announces it.
    pub fn silences(server: &str, cx: &App) -> bool {
        cx.try_global::<Held>().is_some_and(|held| {
            let restarts = held.0.read(cx);

            restarts.held.contains_key(server) || restarts.asking.contains(server)
        })
    }
}

pub fn init(cx: &mut App) {
    let restarts = Restarts::get(cx);
    let (servers, account) = (Servers::get(cx), AccountArea::get(cx));
    let followed = restarts.clone();

    cx.observe(&servers, move |servers, cx| {
        let known: HashSet<String> = servers
            .read(cx)
            .list()
            .iter()
            .map(|server| server.id.clone())
            .collect();

        followed.update(cx, |restarts, _| {
            restarts.held.retain(|server, _| known.contains(server));
        });
    })
    .detach();

    cx.observe(&account, move |_, cx| {
        if !AccountArea::open(cx) {
            restarts.update(cx, |restarts, _| restarts.held.clear());
        }
    })
    .detach();
}

/// Asks the server to restart, for the dashboard and for the app's MCP alike. Only a refusal comes back as an error.
pub fn ask(server: &str, cx: &mut App) -> Task<Result<(), CallError>> {
    let restarts = Restarts::get(cx);
    let client = Runtime::client(cx);
    let server = server.to_owned();

    if Restarts::silences(&server, cx) {
        return Task::ready(Ok(()));
    }

    let snapshot = Snapshot::get(cx).read(cx);
    let uptime = snapshot
        .of(Some(&server))
        .map(|snapshot| snapshot.machine.uptime_s);
    let unreachable = matches!(
        snapshot.reading(Some(&server)),
        Reading::Failed(_) | Reading::Read { stale: Some(_), .. }
    );

    restarts.update(cx, |restarts, _| {
        restarts.asking.insert(server.clone());
    });

    cx.spawn(async move |cx| {
        let answer = client.call::<Value>(&server, REBOOT, (), Call::new()).await;

        cx.update(|cx| {
            restarts.update(cx, |restarts, _| {
                restarts.asking.remove(&server);
            });

            match answer {
                // The machine may go before its answer comes through.
                Err(error) if !error.is_disconnected() || unreachable => Err(error),
                _ => {
                    begin(&server, uptime, cx);

                    Ok(())
                }
            }
        })
    })
}

/// Everything about the server gives way until it is back: its readings, its channels, its terminals, its forwards.
pub fn begin(server: &str, uptime: Option<u64>, cx: &mut App) {
    log::info!("{server}: restarting on request");

    let now = cx.background_executor().now();

    Restarts::get(cx).update(cx, |restarts, cx| {
        restarts.held.insert(
            server.to_owned(),
            Restart {
                since: now,
                uptime,
                down: false,
                overdue: false,
                patience_from: now,
                _watch: None,
            },
        );
        cx.notify();
    });

    Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.forget(server, cx));

    if Servers::get(cx).read(cx).active() == Some(server) {
        Terminals::get(cx).update(cx, |terminals, cx| terminals.pause(cx));
        Consoles::get(cx).update(cx, |consoles, cx| consoles.release(server, cx));
    }

    if let Some(forwards) = Forwards::made(cx) {
        forwards.update(cx, |forwards, cx| forwards.hold_back(server, cx));
    }

    Runtime::client(cx).close(server);
    say(t(cx).shell.restarting_said, server, cx);
    watch(server, PROBE, cx);
}

/// Looks again at once, and grants the usual time again.
pub fn check_now(server: &str, cx: &mut App) {
    let now = cx.background_executor().now();

    Restarts::get(cx).update(cx, |restarts, cx| {
        if let Some(restart) = restarts.held.get_mut(server) {
            restart.patience_from = now;
            restart.overdue = false;
            cx.notify();
        }
    });
    drop_connection(server, cx);
    watch(server, Duration::ZERO, cx);
}

/// The reader gives up waiting: the server is read as any other, and shown for what it answers.
pub fn stop_waiting(server: &str, cx: &mut App) {
    if Restarts::restarting(server, cx) {
        end(server, None, cx);
    }
}

fn watch(server: &str, first: Duration, cx: &mut App) {
    let id = server.to_owned();
    let client = Runtime::client(cx);

    let task = cx.spawn(async move |cx| {
        let mut wait = first;

        loop {
            cx.background_executor().timer(wait).await;
            wait = PROBE;

            let limit = cx.background_executor().timer(PROBE_LIMIT);
            let answer = match select(Box::pin(probe(&client, &id)), limit).await {
                Either::Left((answer, _)) => answer.ok(),
                Either::Right(_) => None,
            };

            if cx.update(|cx| heard(&id, answer, cx)) {
                return;
            }
        }
    });

    Restarts::get(cx).update(cx, |restarts, _| {
        if let Some(restart) = restarts.held.get_mut(server) {
            restart._watch = Some(task);
        }
    });
}

async fn probe(client: &AgentClient, server: &str) -> Result<SnapshotResult, CallError> {
    client
        .call::<SnapshotResult>(server, "snapshot", (), Call::new().polled())
        .await
}

/// What one look found; true once the watch is over.
fn heard(server: &str, answer: Option<SnapshotResult>, cx: &mut App) -> bool {
    let now = cx.background_executor().now();
    let restarts = Restarts::get(cx);
    let Some(rebooted) = restarts.read(cx).of(server).map(|restart| {
        answer
            .as_ref()
            .is_some_and(|snapshot| restart.proves(snapshot.machine.uptime_s, now))
    }) else {
        return true;
    };

    if rebooted {
        // Ended from outside this task, which the restart holds.
        let (server, snapshot) = (server.to_owned(), answer);

        cx.spawn(async move |cx| cx.update(|cx| end(&server, snapshot, cx)))
            .detach();

        return true;
    }

    let gone = answer.is_none();

    restarts.update(cx, |restarts, cx| {
        let Some(restart) = restarts.held.get_mut(server) else {
            return;
        };
        let waited = now.saturating_duration_since(restart.patience_from);

        restart.down |= gone;
        restart.overdue = waited >= PATIENCE || (!restart.down && waited >= IGNORED_AFTER);
        cx.notify();
    });

    if gone {
        drop_connection(server, cx);
    }

    false
}

impl Restart {
    /// Booted since it was asked, whatever this computer's clock says of a sleep in between.
    fn proves(&self, uptime: u64, now: Instant) -> bool {
        let since_asked = now.saturating_duration_since(self.since);

        Duration::from_secs(uptime) < since_asked
            || self.uptime.is_some_and(|before| uptime < before)
    }
}

fn end(server: &str, snapshot: Option<SnapshotResult>, cx: &mut App) {
    let back = snapshot.is_some();

    log::info!("{server}: restart over, back: {back}");
    Restarts::get(cx).update(cx, |restarts, cx| {
        restarts.held.remove(server);
        cx.notify();
    });

    let active = Servers::get(cx).read(cx).active() == Some(server);

    Snapshot::get(cx).update(cx, |held, cx| {
        if let Some(snapshot) = snapshot {
            held.receive(server, snapshot, cx);
        }

        if active {
            held.reread(cx);
        }
    });

    if let Some(forwards) = Forwards::made(cx) {
        forwards.update(cx, |forwards, cx| forwards.let_go(server, cx));
    }

    if back {
        if active {
            Terminals::get(cx).update(cx, |terminals, cx| terminals.unpause(cx));
        }

        Channels::get(cx).update(cx, |channels, cx| channels.back(server, cx));
        say(t(cx).shell.restarted_said, server, cx);
    }
}

/// Lets go of what still hangs on the machine that went: our sessions, and the ssh connection they shared.
fn drop_connection(server: &str, cx: &mut App) {
    Runtime::client(cx).close(server);

    #[cfg(unix)]
    if let Some(target) = Runtime::ssh_target(cx, server) {
        let ssh = Runtime::get(cx).ssh.clone();

        cx.background_executor()
            .spawn(async move {
                let _ = std::process::Command::new(ssh)
                    .args(["-O", "exit"])
                    .args(target.args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            })
            .detach();
    }
}

fn say(sentence: &str, server: &str, cx: &mut App) {
    let name = Runtime::server(cx, server).map_or_else(|| server.to_owned(), |held| held.name);

    announce(fill(sentence, &[("name", &name)]), Urgency::Polite, cx);
}

#[cfg(test)]
mod tests {
    use agent_client::{ChannelState, Purpose, Refusal};
    use gpui::TestAppContext;

    use super::*;
    use crate::demo;
    use crate::i18n::Locale;
    use crate::stores::announcements::Announcements;
    use crate::testing::{self, settle};

    const ATELIER: &str = "demo-atelier";
    const LABO: &str = "demo-labo";

    fn restarting(cx: &mut TestAppContext) {
        cx.update(|cx| {
            testing::app(Locale::En, cx);
            testing::show_recording(ATELIER, cx);
            begin(ATELIER, Some(500_000), cx);
        });
        settle(&cx.executor());
    }

    fn answering(uptime_s: u64) -> Option<SnapshotResult> {
        let mut snapshot = demo::recording(ATELIER)
            .unwrap_or_else(|| panic!("no recording"))
            .snapshot;

        snapshot.machine.uptime_s = uptime_s;
        Some(snapshot)
    }

    fn hear(answer: Option<SnapshotResult>, cx: &mut TestAppContext) {
        cx.update(|cx| heard(ATELIER, answer, cx));
        settle(&cx.executor());
    }

    fn held(cx: &mut TestAppContext) -> bool {
        cx.update(|cx| Restarts::restarting(ATELIER, cx))
    }

    #[gpui::test]
    fn an_answer_before_the_machine_goes_down_does_not_end_the_restart(cx: &mut TestAppContext) {
        restarting(cx);
        cx.executor().advance_clock(Duration::from_secs(3));
        hear(answering(500_003), cx);

        assert!(held(cx), "the agent answered, the machine had not rebooted");
        assert!(cx.update(|cx| Snapshot::get(cx).read(cx).of(Some(ATELIER)).is_none()));

        hear(None, cx);
        cx.executor().advance_clock(Duration::from_secs(40));
        hear(answering(12), cx);

        assert!(!held(cx), "a boot since the request ends it");
        assert!(cx.update(|cx| Snapshot::get(cx).read(cx).of(Some(ATELIER)).is_some()));
    }

    #[gpui::test]
    fn a_boot_is_proved_even_when_no_uptime_was_read_before(cx: &mut TestAppContext) {
        restarting(cx);
        cx.update(|cx| begin(ATELIER, None, cx));
        cx.executor().advance_clock(Duration::from_secs(40));
        hear(answering(500_040), cx);
        assert!(held(cx));

        hear(answering(20), cx);
        assert!(!held(cx));
    }

    #[gpui::test]
    fn nothing_announces_the_cut_and_the_other_server_reads_as_usual(cx: &mut TestAppContext) {
        restarting(cx);
        cx.update(|cx| {
            Channels::get(cx).update(cx, |channels, cx| {
                channels.note(ATELIER, Purpose::Beat, ChannelState::Open, cx);
                channels.note(ATELIER, Purpose::Beat, ChannelState::Lost, cx);

                assert_eq!(channels.state_of(ATELIER), ChannelState::Open);
            });

            let said = Announcements::get(cx).read(cx);

            assert_eq!(said.assertive.as_ref(), "");
            assert!(said.polite.ends_with("is restarting."), "{}", said.polite);

            Servers::get(cx).update(cx, |servers, cx| servers.activate(LABO, cx));
            testing::show_recording(LABO, cx);

            assert!(!Restarts::silences(LABO, cx));
            assert!(Snapshot::get(cx).read(cx).of(Some(LABO)).is_some());
        });
    }

    #[gpui::test]
    fn a_connection_the_app_closed_itself_never_reads_as_a_loss(cx: &mut TestAppContext) {
        cx.update(|cx| {
            testing::app(Locale::En, cx);
            testing::show_recording(ATELIER, cx);

            let snapshot = Snapshot::get(cx);
            let stale = |refusal, cx: &mut App| {
                snapshot.update(cx, |held, cx| {
                    held.take(ATELIER, Err(CallError::Refused(refusal)), cx);

                    matches!(
                        held.reading(Some(ATELIER)),
                        Reading::Read { stale: Some(_), .. }
                    )
                })
            };

            assert!(!stale(Refusal::Closed, cx), "an update closes and reopens");
            assert!(stale(
                Refusal::Dropped {
                    detail: String::new()
                },
                cx
            ));
        });
    }

    #[gpui::test]
    fn a_wait_past_the_usual_says_so_then_ends_on_the_reader_s_word(cx: &mut TestAppContext) {
        restarting(cx);
        hear(None, cx);
        cx.executor().advance_clock(PATIENCE);
        hear(None, cx);

        let overdue = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                Restarts::get(cx)
                    .read(cx)
                    .of(ATELIER)
                    .is_some_and(|restart| restart.overdue)
            })
        };

        assert!(overdue(cx));
        cx.update(|cx| check_now(ATELIER, cx));
        assert!(!overdue(cx), "a new look grants the usual time again");

        cx.update(|cx| stop_waiting(ATELIER, cx));
        assert!(!held(cx));
    }

    #[gpui::test]
    fn a_server_that_never_went_down_is_told_early(cx: &mut TestAppContext) {
        restarting(cx);
        cx.update(|cx| {
            Restarts::get(cx).update(cx, |restarts, _| {
                if let Some(restart) = restarts.held.get_mut(ATELIER) {
                    restart._watch = None;
                    restart.down = false;
                }
            });
        });
        cx.executor().advance_clock(IGNORED_AFTER);
        hear(answering(500_090), cx);

        cx.update(|cx| {
            let restarts = Restarts::get(cx).read(cx);
            let restart = restarts.of(ATELIER).unwrap_or_else(|| panic!("ended"));

            assert!(restart.overdue && !restart.down);
        });
    }

    #[gpui::test]
    fn a_refused_restart_changes_nothing(cx: &mut TestAppContext) {
        cx.update(|cx| {
            testing::app(Locale::En, cx);
            testing::show_recording(ATELIER, cx);
        });

        // The test's launcher knows no server, which the client refuses before any connection.
        let asked = cx.update(|cx| ask(ATELIER, cx));
        let answer = cx.foreground_executor().block_test(asked);

        assert!(answer.is_err());
        assert!(!held(cx));
        assert!(!cx.update(|cx| Restarts::silences(ATELIER, cx)));
        assert!(cx.update(|cx| Snapshot::get(cx).read(cx).of(Some(ATELIER)).is_some()));
    }
}
