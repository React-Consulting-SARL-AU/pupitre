use std::time::{Duration, Instant};

use agent_client::{CallError, REMOVAL_LANES, Refusal};
use contract::schema::FsRemoveResult;
use gpui::{App, AppContext, Context, Entity, EventEmitter, Global};
use serde_json::json;

use crate::i18n::{fill, t};
use crate::runtime::Runtime;
use crate::stores::announcements::{Urgency, announce};
use crate::views::files::paths::{name_of, within};
use crate::views::files::problem::Problem;
use crate::views::files::remote::{Shared, call, stat};

/// A deletion over sooner than this is told by its row alone.
const SEEN_AFTER: Duration = Duration::from_secs(1);
/// How long a finished deletion stays in the sidebar.
const STAYS: Duration = Duration::from_secs(8);
const RECHECK: Duration = Duration::from_secs(5);
/// The agent goes on after a cut; past this on a server that answers, it is taken as stopped.
const GRACE: Duration = Duration::from_secs(300);

#[derive(Debug)]
pub enum Stage {
    Waiting,
    Running,
    /// The connection dropped before the answer: the agent may still be at it.
    Cut,
    Done {
        removed: u64,
    },
    Failed(Problem),
    /// Cut, and still on the server long after.
    StillThere,
}

pub struct Removal {
    pub id: u64,
    pub server: String,
    /// Relative to the agent's root.
    pub path: String,
    pub folder: bool,
    pub since: Instant,
    pub stage: Stage,
    /// Long enough to be told in the sidebar.
    pub seen: bool,
}

impl Removal {
    pub fn going(&self) -> bool {
        matches!(self.stage, Stage::Waiting | Stage::Running | Stage::Cut)
    }

    pub fn name(&self) -> &str {
        name_of(&self.path)
    }
}

/// An entry left the server: whoever shows it, or its folder, reads again.
pub struct Gone {
    pub server: String,
    pub path: String,
}

/// Every deletion asked for on every server, apart from the browser: leaving the page or the server loses none.
pub struct Removals {
    remote: Shared,
    pub list: Vec<Removal>,
    next: u64,
}

impl EventEmitter<Gone> for Removals {}

struct Held(Entity<Removals>);

impl Global for Held {}

impl Removals {
    pub fn get(remote: impl FnOnce(&App) -> Shared, cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let remote = remote(cx);
        let removals = cx.new(|_| Self {
            remote,
            list: Vec::new(),
            next: 1,
        });

        cx.set_global(Held(removals.clone()));
        removals
    }

    /// The entry, or a folder it sits in, is on its way out.
    pub fn going(&self, server: &str, path: &str) -> bool {
        self.list.iter().any(|removal| {
            removal.going() && removal.server == server && within(&removal.path, path).is_some()
        })
    }

    pub fn remove(&mut self, server: &str, path: &str, folder: bool, cx: &mut Context<Self>) {
        if self.going(server, path) {
            return;
        }

        self.list
            .retain(|removal| removal.server != server || removal.path != path);
        self.list.push(Removal {
            id: self.next,
            server: server.to_owned(),
            path: path.to_owned(),
            folder,
            since: cx.background_executor().now(),
            stage: Stage::Waiting,
            seen: false,
        });
        self.next += 1;
        self.start_next(server, cx);
        cx.notify();
    }

    pub fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        self.list.retain(|removal| removal.id != id);
        cx.notify();
    }

    /// Asks again for one that failed or was cut.
    pub fn again(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(at) = self.list.iter().position(|removal| removal.id == id) else {
            return;
        };
        let removal = self.list.remove(at);

        self.remove(&removal.server, &removal.path, removal.folder, cx);
    }

    /// As many folders at once as the client has sessions for; a lone file never waits.
    fn start_next(&mut self, server: &str, cx: &mut Context<Self>) {
        let busy = self
            .list
            .iter()
            .filter(|removal| {
                removal.server == server
                    && removal.folder
                    && matches!(removal.stage, Stage::Running | Stage::Cut)
            })
            .count();
        let mut free = usize::from(REMOVAL_LANES).saturating_sub(busy);
        let mut started = Vec::new();

        for removal in &mut self.list {
            if removal.server != server || !matches!(removal.stage, Stage::Waiting) {
                continue;
            }

            if removal.folder {
                if free == 0 {
                    continue;
                }

                free -= 1;
            }

            removal.stage = Stage::Running;
            started.push((removal.id, removal.path.clone(), removal.folder));
        }

        for (id, path, folder) in started {
            self.run(id, server.to_owned(), path, folder, cx);
        }

        self.show_later(cx);
    }

    fn show_later(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEEN_AFTER).await;

            let _ = this.update(cx, |this, cx| {
                let now = cx.background_executor().now();

                for removal in &mut this.list {
                    let lasted = now.saturating_duration_since(removal.since);

                    removal.seen |= removal.going() && lasted >= SEEN_AFTER;
                }

                cx.notify();
            });
        })
        .detach();
    }

    fn run(&self, id: u64, server: String, path: String, folder: bool, cx: &mut Context<Self>) {
        let remote = self.remote.clone();
        let params = if folder {
            json!({ "path": path, "recursive": true })
        } else {
            json!({ "path": path })
        };

        cx.spawn(async move |this, cx| {
            let answer: Result<FsRemoveResult, _> =
                call(&remote, &server, "fs.remove", params).await;

            let stage = match answer {
                Ok(done) => Stage::Done {
                    removed: done.removed,
                },
                Err(cut) if unanswered(&cut) => {
                    let noted = this.update(cx, |this, cx| this.settle(id, Stage::Cut, cx));

                    if noted.is_err() {
                        return;
                    }

                    outcome_after_a_cut(&remote, &server, &path, cx).await
                }
                Err(error) => Stage::Failed(error.into()),
            };

            let _ = this.update(cx, |this, cx| {
                this.settle(id, stage, cx);
                this.start_next(&server, cx);
            });
        })
        .detach();
    }

    fn settle(&mut self, id: u64, stage: Stage, cx: &mut Context<Self>) {
        let Some(removal) = self.list.iter_mut().find(|removal| removal.id == id) else {
            return;
        };

        removal.stage = stage;

        if let Stage::Failed(_) | Stage::StillThere = removal.stage {
            let said = fill(
                t(cx).files.removal_failed,
                &[("name", name_of(&removal.path))],
            );

            announce(said, Urgency::Assertive, cx);
        }

        if let Stage::Done { .. } = removal.stage {
            let gone = Gone {
                server: removal.server.clone(),
                path: removal.path.clone(),
            };

            if removal.seen {
                said_aloud(removal.name(), &gone.server, cx);
            }

            cx.emit(gone);
            self.fade(id, cx);
        }

        cx.notify();
    }

    fn fade(&mut self, id: u64, cx: &mut Context<Self>) {
        let seen = self
            .list
            .iter()
            .any(|removal| removal.id == id && removal.seen);

        if !seen {
            self.list.retain(|removal| removal.id != id);
            return;
        }

        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STAYS).await;

            let _ = this.update(cx, |this, cx| this.dismiss(id, cx));
        })
        .detach();
    }
}

fn unanswered(error: &CallError) -> bool {
    error.is_disconnected() || matches!(error, CallError::Refused(Refusal::Timeout { .. }))
}

/// Asks the server, once it answers again, whether the entry is still there. Never deletes a second time by itself.
async fn outcome_after_a_cut(
    remote: &Shared,
    server: &str,
    path: &str,
    cx: &mut gpui::AsyncApp,
) -> Stage {
    let mut answering_since: Option<Instant> = None;

    loop {
        cx.background_executor().timer(RECHECK).await;

        match stat(remote, server, path, false).await {
            // The agent words a missing path as a bad request.
            Err(CallError::Agent(error)) if error.code == "bad_request" => {
                return Stage::Done { removed: 0 };
            }
            Err(error) if unanswered(&error) => answering_since = None,
            Err(error) => return Stage::Failed(error.into()),
            Ok(_) => {
                let now = cx.background_executor().now();
                let since = *answering_since.get_or_insert(now);

                if now.saturating_duration_since(since) >= GRACE {
                    return Stage::StillThere;
                }
            }
        }
    }
}

fn said_aloud(name: &str, server: &str, cx: &mut App) {
    let server = Runtime::server(cx, server).map_or_else(|| server.to_owned(), |held| held.name);
    let said = fill(
        t(cx).files.removal_said,
        &[("name", name), ("server", &server)],
    );

    announce(said, Urgency::Polite, cx);
}
