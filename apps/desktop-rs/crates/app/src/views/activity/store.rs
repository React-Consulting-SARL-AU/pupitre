use std::collections::BTreeSet;
use std::time::Duration;

use agent_client::{Call, CallError};
use contract::License;
use contract::schema::{
    ProcessKillParams, ProcessKillResult, ProcessesListResult, ProcessesListResultProcessesItem,
    SessionsCleanResult,
};
use gpui::{App, AppContext, Context, Entity, Global, Subscription, Task};

use crate::runtime::Runtime;
use crate::stores::pending::{Gestures, Pending};
use crate::stores::servers::{Servers, Switched};
use crate::stores::snapshot::Snapshot;

const POLL: Duration = Duration::from_secs(8);

/// Electron's processes half of `stores/snapshot.ts`: the table the agent lists, and the stops it was asked for.
pub struct Activity {
    server: Option<String>,
    pub processes: Vec<ProcessesListResultProcessesItem>,
    /// The rows stay those of the last successful read.
    pub reading_problem: Option<CallError>,
    pub problem: Option<CallError>,
    stopped: BTreeSet<i64>,
    pending: Pending,
    poll: Option<Task<()>>,
    _switched: Subscription,
}

struct Held(Entity<Activity>);

impl Global for Held {}

impl Gestures for Activity {
    fn pending(&mut self) -> &mut Pending {
        &mut self.pending
    }
}

pub fn kill_key(pid: i64) -> String {
    format!("kill:{pid}")
}

pub const CLEAN: &str = "clean";

impl Activity {
    /// Made on the first visit, then kept polling the driven server, as Electron's shell did.
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let servers = Servers::get(cx);
        let activity = cx.new(|cx| {
            let switched = cx.subscribe(&servers, |activity: &mut Self, _, _: &Switched, cx| {
                activity.restart(cx);
            });
            let mut activity = Self {
                server: None,
                processes: Vec::new(),
                reading_problem: None,
                problem: None,
                stopped: BTreeSet::new(),
                pending: Pending::default(),
                poll: None,
                _switched: switched,
            };

            activity.restart(cx);
            activity
        });

        cx.set_global(Held(activity.clone()));
        activity
    }

    /// Pids still listed by the read that followed their stop: their button forces.
    pub fn lingering(&self) -> &BTreeSet<i64> {
        &self.stopped
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        self.server = Servers::get(cx).read(cx).active().map(str::to_owned);
        self.processes.clear();
        self.reading_problem = None;
        self.problem = None;
        self.stopped.clear();
        self.reread(cx);
    }

    /// Read now, then on the poll; a restricted agent refuses the table, so it is not asked, and in the tray nothing shows it.
    pub fn reread(&mut self, cx: &mut Context<Self>) {
        self.poll = self.server.clone().map(|server| {
            let client = Runtime::client(cx);

            cx.spawn(async move |this, cx| {
                loop {
                    let idle = this
                        .update(cx, |_, cx| {
                            restricted(&server, cx) || !Snapshot::get(cx).read(cx).watched()
                        })
                        .unwrap_or(true);

                    if !idle {
                        let answer = client
                            .call::<ProcessesListResult>(
                                &server,
                                "processes.list",
                                (),
                                Call::new().polled(),
                            )
                            .await;

                        if this
                            .update(cx, |this, cx| this.take(&server, answer, cx))
                            .is_err()
                        {
                            return;
                        }
                    }

                    cx.background_executor().timer(POLL).await;
                }
            })
        });
    }

    /// A recorded table as if the poll had just read it, with the given pids already asked to stop.
    #[cfg(test)]
    pub fn show(&mut self, listed: ProcessesListResult, stopped: &[i64], cx: &mut Context<Self>) {
        let server = self.server.clone().unwrap_or_default();

        self.poll = None;
        self.stopped.extend(stopped);
        self.take(&server, Ok(listed), cx);
    }

    pub fn take(
        &mut self,
        server: &str,
        answer: Result<ProcessesListResult, CallError>,
        cx: &mut Context<Self>,
    ) {
        if self.server.as_deref() != Some(server) {
            return;
        }

        match answer {
            Ok(listed) => {
                self.stopped
                    .retain(|pid| listed.processes.iter().any(|process| process.pid == *pid));
                self.processes = listed.processes;
                self.reading_problem = None;
            }
            Err(error) => self.reading_problem = Some(error),
        }

        cx.notify();
    }

    pub fn stop(&mut self, pid: i64, force: bool, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let client = Runtime::client(cx);
        let params = ProcessKillParams {
            force: force.then_some(true),
            pid,
        };
        let work = async move {
            client
                .call::<ProcessKillResult>(&server, "process.kill", params, Call::new())
                .await
        };

        self.gesture(kill_key(pid), cx, work, move |this, answer, cx| {
            if answer.is_ok() {
                this.stopped.insert(pid);
            }

            this.problem = answer.err();
            this.reread(cx);
        });
    }

    pub fn clean_sessions(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let client = Runtime::client(cx);
        let work = async move {
            client
                .call::<SessionsCleanResult>(&server, "sessions.clean", (), Call::new())
                .await
        };

        self.gesture(CLEAN, cx, work, |this, answer, cx| {
            this.problem = answer.err();
            Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
        });
    }

    pub fn dismiss_problem(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
    }

    pub fn is_pending(&self, key: &str) -> bool {
        self.pending.is(key)
    }
}

fn restricted(server: &str, cx: &App) -> bool {
    Snapshot::get(cx)
        .read(cx)
        .of(Some(server))
        .is_some_and(|snapshot| snapshot.license == License::Restricted)
}

#[cfg(test)]
mod tests {
    use contract::schema::ProcessesListResultProcessesItem as Row;
    use gpui::TestAppContext;

    use super::*;
    use crate::i18n::Locale;
    use crate::testing;

    fn row(pid: i64) -> Row {
        Row {
            command: format!("node {pid}"),
            cpu: 12.,
            pid,
            project: String::new(),
            ram_mb: 300,
        }
    }

    #[gpui::test]
    fn a_stopped_process_lingers_only_while_the_agent_still_lists_it(cx: &mut TestAppContext) {
        let activity = cx.update(|cx| {
            testing::app(Locale::En, cx);
            Activity::get(cx)
        });

        activity.update(cx, |activity, cx| {
            let server = activity.server.clone().unwrap_or_default();

            activity.stopped.insert(7);
            activity.take(
                &server,
                Ok(ProcessesListResult {
                    processes: vec![row(7), row(9)],
                }),
                cx,
            );

            assert!(activity.lingering().contains(&7));

            activity.take(
                &server,
                Ok(ProcessesListResult {
                    processes: vec![row(9)],
                }),
                cx,
            );

            assert!(activity.lingering().is_empty());
            assert_eq!(activity.processes.len(), 1);
        });
    }

    #[gpui::test]
    fn a_refused_read_keeps_the_last_rows(cx: &mut TestAppContext) {
        let activity = cx.update(|cx| {
            testing::app(Locale::En, cx);
            Activity::get(cx)
        });

        cx.run_until_parked();

        activity.update(cx, |activity, cx| {
            let server = activity.server.clone().unwrap_or_default();

            activity.take(
                &server,
                Ok(ProcessesListResult {
                    processes: vec![row(3)],
                }),
                cx,
            );
            activity.take(
                &server,
                Err(CallError::Refused(agent_client::Refusal::Closed)),
                cx,
            );

            assert_eq!(activity.processes.len(), 1);
            assert!(activity.reading_problem.is_some());
        });
    }

    #[gpui::test]
    fn an_answer_for_a_server_left_behind_is_dropped(cx: &mut TestAppContext) {
        let activity = cx.update(|cx| {
            testing::app(Locale::En, cx);
            Activity::get(cx)
        });

        activity.update(cx, |activity, cx| {
            activity.take(
                "elsewhere",
                Ok(ProcessesListResult {
                    processes: vec![row(3)],
                }),
                cx,
            );

            assert!(activity.processes.is_empty());
        });
    }
}
