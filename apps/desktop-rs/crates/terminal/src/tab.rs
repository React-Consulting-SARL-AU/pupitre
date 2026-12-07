use std::io::Read;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{AppContext, ClipboardItem, Context, Entity, EventEmitter, Subscription, Task};

use agent_client::Refusal;

use crate::activity::{Activity, AgentState, ConsoleKind};
use crate::attach::AttachRequest;
use crate::batch::{Delivery, TerminalBatch};
use crate::links::{LoginAddress, login_address};
use crate::run::kill_session;
use crate::screen::{Screen, Size};
use crate::session::{SessionEvent, TerminalSession, TmuxLauncher};
use crate::settings::TerminalSettings;
use crate::shortcuts::Shortcut;
use crate::timing::{self, Step};
use crate::view::{TerminalEvent, TerminalView};

const START_SIZE: Size = Size { cols: 80, rows: 24 };
const DRAIN_AT_ONCE: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Opening,
    Open,
    /// `clean` when the program ended on its own, as tmux's exit code 0; otherwise the link broke.
    Ended {
        clean: bool,
    },
    /// Worded by the app, as the agent or this computer refused.
    Failed {
        message: String,
        fix: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabEvent {
    Status(Status),
    Title(Option<String>),
    /// A login address appeared; only its host is told, the address stays here until opened.
    Login {
        host: String,
    },
    OpenLink(String),
    Shortcut(Shortcut),
    Paths(String),
    Command(String),
}

/// Who a tab is: its id is persisted, so the same tab reattaches to the session that kept running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabSpec {
    pub id: String,
    pub server: String,
    pub kind: ConsoleKind,
    pub project: Option<String>,
}

/// One terminal: the painted view, the tmux client behind it, and what the program is doing.
pub struct TerminalTab {
    spec: TabSpec,
    view: Entity<TerminalView>,
    launcher: Arc<dyn TmuxLauncher>,
    settings: TerminalSettings,
    session: Option<TerminalSession>,
    session_name: Option<String>,
    status: Status,
    activity: Activity,
    login: Option<LoginAddress>,
    title: Option<String>,
    batch: TerminalBatch,
    replaying: bool,
    flush: Option<Task<()>>,
    pump: Option<Task<()>>,
    _view_events: Subscription,
}

impl EventEmitter<TabEvent> for TerminalTab {}

impl TerminalTab {
    pub fn new(
        spec: TabSpec,
        launcher: Arc<dyn TmuxLauncher>,
        settings: TerminalSettings,
        cx: &mut Context<Self>,
    ) -> Self {
        let read_only = spec.kind == ConsoleKind::Process;
        let view = cx.new(|cx| {
            let mut view =
                TerminalView::new(Screen::with_settings(START_SIZE, &settings), settings, cx);

            view.set_read_only(read_only);
            view
        });
        let view_events = cx.subscribe(&view, Self::view_event);

        Self {
            activity: Activity::new(spec.kind, Instant::now()),
            spec,
            view,
            launcher,
            settings,
            session: None,
            session_name: None,
            status: Status::Opening,
            login: None,
            title: None,
            batch: TerminalBatch::default(),
            replaying: false,
            flush: None,
            pump: None,
            _view_events: view_events,
        }
    }

    pub fn spec(&self) -> &TabSpec {
        &self.spec
    }

    pub fn view(&self) -> &Entity<TerminalView> {
        &self.view
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn session_name(&self) -> Option<&str> {
        self.session_name.as_deref()
    }

    pub fn state(&self, now: Instant) -> AgentState {
        self.activity.state(now)
    }

    pub fn pending_login(&self) -> Option<&LoginAddress> {
        self.login.as_ref()
    }

    /// The tab waits on the agent for its command line.
    pub fn begin(&mut self, cx: &mut Context<Self>) {
        self.let_go();
        self.set_status(Status::Opening, cx);
    }

    /// Opens the tmux client on the line `run` worked out; a previous one under this tab is let go first.
    pub fn attach(
        &mut self,
        tmux: String,
        session: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), Refusal> {
        self.let_go();

        let size = self.view.read(cx).screen().size();
        let request = AttachRequest {
            tmux,
            cols: size.cols,
            rows: size.rows,
            history: u32::try_from(self.settings.scrollback).unwrap_or(u32::MAX),
            transient: self.spec.kind == ConsoleKind::Process,
        };

        let (opened, events) =
            TerminalSession::open(self.launcher.as_ref(), &self.spec.server, &request)?;

        self.session = Some(opened);
        self.session_name = session;
        self.activity = Activity::new(self.spec.kind, Instant::now());
        self.pump = Some(self.pump_events(events, cx));
        self.set_status(Status::Open, cx);

        Ok(())
    }

    /// The reader's settings, live: the next reattach asks tmux for as much history as the grid now keeps.
    pub fn set_settings(&mut self, settings: TerminalSettings, cx: &mut Context<Self>) {
        self.settings = settings;
        self.view
            .update(cx, |view, cx| view.set_settings(settings, cx));
    }

    /// What kept the tab from opening, in the screen's words.
    pub fn fail(&mut self, message: String, fix: Option<String>, cx: &mut Context<Self>) {
        self.set_status(Status::Failed { message, fix }, cx);
    }

    /// tmux's scrollback goes too, or the next attach would bring the cleared lines back.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            session.clear_history();
        }

        self.view.update(cx, |view, cx| {
            view.screen_mut().clear();
            view.scroll_to_bottom(cx);
        });
    }

    pub fn dismiss_login(&mut self, cx: &mut Context<Self>) {
        self.login = None;
        cx.notify();
    }

    /// Quitting only lets go of the pipe, tmux keeps the session; `end` is closing the tab, which ends it for good.
    pub fn close(&mut self, end: bool, cx: &mut Context<Self>) {
        self.let_go();

        if end
            && let Some(command) = self.session_name.as_deref().and_then(kill_session)
            && let Ok(spawned) = self.launcher.launch(&self.spec.server, &command)
        {
            thread::spawn(move || {
                drop(spawned.stdin);

                let mut drained = Vec::new();

                spawned.stdout.take(1 << 16).read_to_end(&mut drained).ok();
                (spawned.reap)();
            });
        }

        cx.notify();
    }

    fn let_go(&mut self) {
        if let Some(session) = self.session.take() {
            session.close();
        }

        self.pump = None;
        self.flush = None;
        self.batch.drop_session(&self.spec.id);
    }

    fn set_status(&mut self, status: Status, cx: &mut Context<Self>) {
        self.status = status.clone();
        cx.emit(TabEvent::Status(status));
        cx.notify();
    }

    fn pump_events(
        &mut self,
        mut events: UnboundedReceiver<SessionEvent>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |tab, cx| {
            while let Some(first) = events.next().await {
                let mut waiting = vec![first];

                // A flood queues hundreds of chunks between two wakeups of the app thread: they go in one update.
                while waiting.len() < DRAIN_AT_ONCE
                    && let Ok(event) = events.try_recv()
                {
                    waiting.push(event);
                }

                let received = tab.update(cx, |tab, cx| {
                    for event in waiting {
                        tab.received(event, cx);
                    }
                });

                if received.is_err() {
                    break;
                }
            }
        })
    }

    fn received(&mut self, event: SessionEvent, cx: &mut Context<Self>) {
        let now = Instant::now();

        match event {
            // A reattached agent's whole screen is not work it just did.
            SessionEvent::Data {
                bytes,
                replay: true,
            } => {
                self.replaying = true;
                self.show(vec![(self.spec.id.clone(), bytes)], cx);
                self.replaying = false;
            }
            SessionEvent::Data {
                bytes,
                replay: false,
            } => {
                self.activity.note_output(bytes.len(), now);

                let delivery = self.batch.push(&self.spec.id, &bytes, now);
                let step = if delivery.is_empty() {
                    Step::Held
                } else {
                    Step::Delivered
                };

                timing::mark(step, &self.spec.id, bytes.len());
                self.show(delivery, cx);
                self.schedule_flush(cx);
            }
            SessionEvent::Copied { text } => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            SessionEvent::Exit { clean } => {
                let rest = self.batch.flush(now);

                self.show(rest, cx);
                self.session = None;
                self.activity.finished = true;
                self.set_status(Status::Ended { clean }, cx);
            }
        }
    }

    fn schedule_flush(&mut self, cx: &mut Context<Self>) {
        let Some(deadline) = self.batch.deadline() else {
            return;
        };

        if self.flush.is_some() {
            return;
        }

        let wait = deadline.saturating_duration_since(Instant::now());

        self.flush = Some(cx.spawn(async move |tab, cx| {
            cx.background_executor().timer(wait).await;
            tab.update(cx, |tab, cx| {
                tab.flush = None;

                let delivery = tab.batch.flush(Instant::now());
                let flushed = delivery.iter().map(|(_, bytes)| bytes.len()).sum();

                timing::mark(Step::Delivered, &tab.spec.id, flushed);
                tab.show(delivery, cx);
            })
            .ok();
        }));
    }

    fn show(&mut self, delivery: Delivery, cx: &mut Context<Self>) {
        if delivery.is_empty() {
            return;
        }

        let parsed: usize = delivery.iter().map(|(_, bytes)| bytes.len()).sum();

        self.view.update(cx, |view, cx| {
            for (_, bytes) in &delivery {
                view.feed(bytes, cx);
            }
        });
        timing::mark(Step::Parsed, &self.spec.id, parsed);
        self.read_login(cx);
    }

    /// tmux paints row by row and splits long addresses into fragments: only the screen reassembles them.
    fn read_login(&mut self, cx: &mut Context<Self>) {
        let screen = self.view.read(cx).screen();
        let found = login_address(
            &screen.visible_lines(),
            usize::from(screen.size().cols),
            self.login.clone(),
        );

        let Some(found) = found else {
            return;
        };

        if self.login.as_ref().map(|login| &login.url) == Some(&found.url) {
            return;
        }

        cx.emit(TabEvent::Login {
            host: found.host.clone(),
        });
        self.login = Some(found);
        cx.notify();
    }

    fn view_event(
        &mut self,
        _: Entity<TerminalView>,
        event: &TerminalEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TerminalEvent::Input(bytes) => {
                if let Some(session) = &self.session {
                    self.activity.note_keystroke(Instant::now());
                    timing::mark(Step::Key, &self.spec.id, bytes.len());
                    session.write(bytes);
                    timing::mark(Step::Written, &self.spec.id, bytes.len());
                }
            }
            TerminalEvent::Resize(size) => {
                if let Some(session) = &self.session {
                    session.resize(size.cols, size.rows);
                }
            }
            TerminalEvent::OpenLink(url) => cx.emit(TabEvent::OpenLink(url.clone())),
            TerminalEvent::Shortcut(shortcut) => cx.emit(TabEvent::Shortcut(*shortcut)),
            TerminalEvent::Paths(asked) => cx.emit(TabEvent::Paths(asked.clone())),
            TerminalEvent::Command(line) => cx.emit(TabEvent::Command(line.clone())),
            TerminalEvent::Bell => {
                if !self.replaying {
                    self.activity.bell = true;
                    cx.notify();
                }
            }
            TerminalEvent::Title(title) => {
                self.title = title.clone();
                cx.emit(TabEvent::Title(title.clone()));
                cx.notify();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui::TestAppContext;

    use super::*;
    use crate::fake::FakeLauncher;

    fn spec(server: &str, kind: ConsoleKind) -> TabSpec {
        TabSpec {
            id: "t1".into(),
            server: server.into(),
            kind,
            project: Some("atelier".into()),
        }
    }

    fn settle(cx: &mut TestAppContext) {
        for _ in 0..20 {
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn row(tab: &Entity<TerminalTab>, cx: &mut TestAppContext, line: i32) -> String {
        tab.read_with(cx, |tab, cx| tab.view.read(cx).screen().row_text(line))
    }

    #[gpui::test]
    fn opens_on_the_fake_tmux_shows_its_screen_and_runs_keys(cx: &mut TestAppContext) {
        // The fake tmux answers from its own threads, as ssh would.
        cx.executor().allow_parking();
        cx.update(ui::init);

        let launcher = Arc::new(FakeLauncher::default());
        let tab = cx.new(|cx| {
            TerminalTab::new(
                spec("demo", ConsoleKind::Shell),
                launcher.clone(),
                TerminalSettings::default(),
                cx,
            )
        });
        let seen = Rc::new(RefCell::new(Vec::new()));
        let recorder = seen.clone();

        cx.update(|cx| {
            cx.subscribe(&tab, move |_, event: &TabEvent, _| {
                recorder.borrow_mut().push(event.clone())
            })
            .detach();
        });
        tab.update(cx, |tab, cx| {
            tab.attach(
                "new-session -A -s shell-atelier-t1".into(),
                Some("shell-atelier-t1".into()),
                cx,
            )
        })
        .expect("the demo server answers");
        settle(cx);

        assert_eq!(
            tab.read_with(cx, |tab, _| tab.status().clone()),
            Status::Open
        );
        assert!(row(&tab, cx, 0).starts_with("dev@demo"));
        assert_ne!(
            tab.read_with(cx, |tab, _| tab.state(Instant::now())),
            AgentState::Finished
        );

        tab.update(cx, |tab, cx| {
            tab.view
                .update(cx, |_, cx| cx.emit(TerminalEvent::Input(b"pwd\r".to_vec())))
        });
        settle(cx);

        assert_eq!(row(&tab, cx, 1), "/home/dev/projects/atelier");

        tab.update(cx, |tab, cx| tab.close(true, cx));
        settle(cx);

        assert!(
            launcher
                .launched()
                .contains(&"demo: tmux kill-session -t '=shell-atelier-t1'".to_owned())
        );
        assert!(seen.borrow().contains(&TabEvent::Status(Status::Open)));
    }

    #[gpui::test]
    fn refuses_a_server_out_of_reach_and_keeps_the_words_it_is_given(cx: &mut TestAppContext) {
        cx.update(ui::init);

        let tab = cx.new(|cx| {
            TerminalTab::new(
                spec("gone", ConsoleKind::Process),
                Arc::new(FakeLauncher::default()),
                TerminalSettings::default(),
                cx,
            )
        });
        let refused = tab.update(cx, |tab, cx| {
            tab.attach("attach-session -t '=pupitre-view-1'".into(), None, cx)
        });

        assert_eq!(refused, Err(Refusal::UnknownServer));

        tab.update(cx, |tab, cx| {
            tab.fail("gone".into(), Some("pick another".into()), cx)
        });

        assert_eq!(
            tab.read_with(cx, |tab, _| tab.status().clone()),
            Status::Failed {
                message: "gone".into(),
                fix: Some("pick another".into())
            }
        );
    }

    #[gpui::test]
    fn finds_the_login_address_an_agent_prints(cx: &mut TestAppContext) {
        cx.update(ui::init);

        let tab = cx.new(|cx| {
            TerminalTab::new(
                spec("demo", ConsoleKind::Agent),
                Arc::new(FakeLauncher::default()),
                TerminalSettings::default(),
                cx,
            )
        });

        tab.update(cx, |tab, cx| {
            tab.received(
                SessionEvent::Data {
                    bytes: b"Open https://claude.ai/oauth/authorize?code=true&state=abc\r\n"
                        .to_vec(),
                    replay: false,
                },
                cx,
            )
        });
        settle(cx);

        assert_eq!(
            tab.read_with(cx, |tab, _| tab
                .pending_login()
                .map(|login| login.host.clone())),
            Some("claude.ai".into())
        );
    }
}
