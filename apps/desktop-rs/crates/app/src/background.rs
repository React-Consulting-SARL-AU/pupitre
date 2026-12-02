//! The app without a window (Electron's background mode): the tray holds it while the laptop's agents or a kept
//! forward still need it. Own folder only, like `os.rs`: a test never builds a tray.

use std::time::Duration;

use futures::StreamExt;
use gpui::{App, AppContext, Entity, Global};
use integration::{BackgroundMode, LastWindow, on_last_window_closed, subscribe_power};
use system::{
    BackgroundNeeds, NativeTray, PowerEvent, PowerWatch, SystemDock, Tray, TrayAction, TrayForward,
    TrayLine, TrayWords, tray_action, tray_entries, tray_lines,
};

use crate::i18n::{Strings, fill, spoken};
use crate::runtime::Runtime;
use crate::stores::account::AccountArea;
use crate::stores::servers::Servers;
use crate::views::forwards::store::Forwards;

/// The tray's clicks are polled: the system tray has no callback into GPUI's loop.
const POLL: Duration = Duration::from_millis(250);
const TITLE: &str = "title";

/// Whether the laptop's agents are being served (the MCP socket); written by whoever opens the socket.
#[derive(Default)]
pub struct AgentsListening(pub bool);

impl Global for AgentsListening {}

pub struct Background {
    mode: BackgroundMode<NativeTray, SystemDock>,
}

struct Held(Entity<Background>);

impl Global for Held {}

/// How a window comes back: the dock, the tray's Open and an approval waiting on the owner all go through it.
struct Reopen(fn(&mut App));

impl Global for Reopen {}

/// Set while ⌘Q closes the windows: the app goes to the tray whatever it holds.
struct Hiding;

impl Global for Hiding {}

/// ⌘Q: the windows close and the app stays in the tray; only the menu's and the tray's Quit end it.
pub fn hide(cx: &mut App) {
    let windows = cx.windows();

    log::info!(
        "⌘Q: {} windows to close, the app goes to the tray",
        windows.len()
    );

    if windows.is_empty() {
        show_tray(cx);
        return;
    }

    cx.set_global(Hiding);

    for window in windows {
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
}

/// Held for the run: dropping it stops the wake watcher.
struct Waking {
    _watch: PowerWatch,
}

impl Global for Waking {}

pub(crate) fn needs(cx: &mut App) -> BackgroundNeeds {
    let kept_forwards = Forwards::made(cx).map_or(0, |forwards| {
        forwards
            .read(cx)
            .list()
            .iter()
            .filter(|forward| forward.kept)
            .count()
    });

    BackgroundNeeds {
        agents_listening: cx
            .try_global::<AgentsListening>()
            .is_some_and(|held| held.0),
        kept_forwards,
    }
}

struct Words(&'static Strings);

impl TrayWords for Words {
    fn open(&self) -> String {
        self.0.menu.tray_open.to_owned()
    }

    fn quit(&self) -> String {
        self.0.menu.quit.to_owned()
    }

    fn agents_listening(&self) -> String {
        self.0.menu.tray_agents.to_owned()
    }

    fn forward(&self, label: &str, port: u16, server: &str, down: bool) -> String {
        let port = port.to_string();
        let values = [
            ("label", label),
            ("server", server),
            ("port", port.as_str()),
        ];

        if down {
            fill(self.0.menu.tray_forward_down, &values)
        } else {
            fill(self.0.menu.tray_forward, &values)
        }
    }
}

fn lines(cx: &mut App) -> Vec<TrayLine> {
    let servers = Servers::get(cx).read(cx).list().to_vec();
    let held = Forwards::made(cx).map(|forwards| forwards.read(cx).list());
    let forwards: Vec<TrayForward> = held
        .unwrap_or_default()
        .into_iter()
        .map(|forward| TrayForward {
            server: servers
                .iter()
                .find(|server| server.id == forward.server_id)
                .map_or_else(|| forward.server_id.clone(), |server| server.name.clone()),
            id: forward.id,
            label: forward.label,
            local_port: forward.local_port,
            reconnecting: forward.reconnecting,
        })
        .collect();
    let agents = needs(cx).agents_listening;
    let strings = spoken().strings();
    let worded = tray_lines(&tray_entries(agents, &forwards), &Words(strings));

    if !Runtime::is_trial(cx) {
        return worded;
    }

    let title = TrayLine::Item {
        id: TITLE.to_owned(),
        label: strings.menu.app_trial.to_owned(),
        enabled: false,
    };

    [title, TrayLine::Separator]
        .into_iter()
        .chain(worded)
        .collect()
}

fn decided(needs: &BackgroundNeeds, decision: &LastWindow) {
    let kept = match decision {
        LastWindow::Quit => "quits",
        LastWindow::Background => "stays in the tray",
    };

    log::info!(
        "last window closed: the app {kept} (agents listening: {}, kept forwards: {})",
        needs.agents_listening,
        needs.kept_forwards
    );
}

/// Shows the tray, or repaints it when it already shows: a forward reconnecting or back changes its lines.
fn show_tray(cx: &mut App) {
    let shown = lines(cx);

    if let Some(held) = cx.try_global::<Held>().map(|held| held.0.clone()) {
        held.update(cx, |background, _| {
            if let Err(error) = background.mode.enter(&shown) {
                log::error!("the tray did not show: {error}");
            }
        });
    }
}

fn in_background(cx: &App) -> bool {
    cx.try_global::<Held>()
        .is_some_and(|held| held.0.read(cx).mode.active())
}

/// Leaves the tray for a window: the dock, the tray's Open, and an approval that needs the owner's answer.
pub fn bring_back(cx: &mut App) {
    if let Some(held) = cx.try_global::<Held>().map(|held| held.0.clone()) {
        held.update(cx, |background, _| background.mode.leave());
    }

    if cx.windows().is_empty()
        && let Some(reopen) = cx.try_global::<Reopen>().map(|held| held.0)
    {
        log::info!("background: a window is opened again");
        reopen(cx);
    }

    cx.activate(true);
}

/// Electron's `powerMonitor` `resume`: the kept forwards come back at once instead of waiting out their backoff.
fn watch_wake(cx: &mut App) {
    let (woke, mut wakes) = futures::channel::mpsc::unbounded::<PowerEvent>();

    match subscribe_power(move |event| {
        let _ = woke.unbounded_send(event);
    }) {
        Ok(watch) => cx.set_global(Waking { _watch: watch }),
        Err(error) => {
            log::warn!("wake events unavailable: {error}");
            return;
        }
    }

    cx.spawn(async move |cx| {
        while let Some(event) = wakes.next().await {
            if event == PowerEvent::Resume {
                log::info!("woke: the account is read again and the kept forwards revived");
                cx.update(|cx| {
                    AccountArea::get(cx).update(cx, |area, cx| area.refresh(cx));

                    if let Some(forwards) = Forwards::made(cx) {
                        forwards.update(cx, |forwards, cx| forwards.revive(cx));
                    }
                });
            }
        }
    })
    .detach();
}

/// At start, window or not: the kept forwards reopen (their server gone, they are let go), and the tray follows
/// their state while it shows.
fn follow_forwards(cx: &mut App) {
    AccountArea::once_open(cx, reopen_forwards);
}

/// Behind the gate no kept forward reopens: the first opening of the gate does it.
fn reopen_forwards(cx: &mut App) {
    let forwards = Forwards::get(cx);
    let kept = forwards
        .read(cx)
        .list()
        .iter()
        .filter(|forward| forward.kept)
        .count();

    log::info!("start: {kept} kept forwards reopened");

    cx.observe(&forwards, |_, cx| {
        if in_background(cx) {
            show_tray(cx);
        }
    })
    .detach();
}

/// A start with no window (a login with something to hold) goes straight to the tray.
pub fn hold_without_window(cx: &mut App) {
    if cx.windows().is_empty() {
        log::info!("start: held in the tray");
        show_tray(cx);
    }
}

/// How `bring_back` opens a window when none is left.
pub(crate) fn on_reopen(reopen: fn(&mut App), cx: &mut App) {
    cx.set_global(Reopen(reopen));
}

/// The last window closed: the tray keeps the app when something still needs it, otherwise it quits.
pub fn install(reopen: fn(&mut App), cx: &mut App) {
    on_reopen(reopen, cx);
    watch_wake(cx);
    follow_forwards(cx);

    let tray = NativeTray::new(&Runtime::identity(cx));
    let background = cx.new(|_| Background {
        mode: BackgroundMode::new(tray, SystemDock),
    });

    cx.set_global(Held(background.clone()));

    cx.on_window_closed(move |cx, _| {
        if !cx.windows().is_empty() {
            return;
        }

        let needs = needs(cx);
        let decision = if cx.has_global::<Hiding>() {
            cx.remove_global::<Hiding>();
            LastWindow::Background
        } else {
            on_last_window_closed(&needs)
        };

        decided(&needs, &decision);

        match decision {
            LastWindow::Quit => cx.quit(),
            LastWindow::Background => show_tray(cx),
        }
    })
    .detach();

    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(POLL).await;

            let clicked = cx.update(|cx| {
                background.update(cx, |background, _| {
                    background
                        .mode
                        .active()
                        .then(|| background.mode.tray.clicked())
                        .flatten()
                })
            });

            match clicked.as_deref().and_then(tray_action) {
                None => {}
                Some(TrayAction::Quit) => {
                    log::info!("tray: quit");
                    cx.update(|cx| cx.quit());
                }
                Some(TrayAction::Open) => {
                    log::info!("tray: open");
                    cx.update(bring_back);
                }
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use gpui::{Context, IntoElement, Render, TestAppContext, Window, WindowOptions, div};

    use super::*;
    use crate::i18n::Locale;
    use crate::runtime::mcp::window_for_approval;
    use crate::testing;

    struct Blank;

    impl Render for Blank {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn open_blank(cx: &mut App) {
        if let Err(error) = cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| Blank)) {
            panic!("{error}");
        }
    }

    #[gpui::test]
    fn an_approval_asked_from_the_tray_brings_a_window_back_to_ask_in(cx: &mut TestAppContext) {
        cx.update(|cx| testing::app(Locale::En, cx));

        assert!(cx.update(|cx| cx.windows().is_empty()));
        assert!(
            !cx.update(window_for_approval),
            "with no way to open a window the change is refused"
        );

        cx.update(|cx| on_reopen(open_blank, cx));

        assert!(cx.update(window_for_approval));
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);
        assert!(cx.update(window_for_approval));
        assert_eq!(
            cx.update(|cx| cx.windows().len()),
            1,
            "a second ask opens no second window"
        );
    }

    #[test]
    fn the_tray_says_each_forward_and_only_open_and_quit_answer_a_click() {
        let words = Words(Locale::Fr.strings());
        let forward = TrayForward {
            id: "f1".to_owned(),
            label: "shop/web".to_owned(),
            local_port: 3000,
            server: "Atelier".to_owned(),
            reconnecting: false,
        };
        let lines = tray_lines(&tray_entries(true, &[forward]), &words);
        let labels: Vec<String> = lines
            .iter()
            .filter_map(|line| match line {
                TrayLine::Item { label, .. } => Some(label.clone()),
                TrayLine::Separator => None,
            })
            .collect();

        assert!(
            labels
                .iter()
                .any(|label| label.contains("shop/web") && label.contains("3000"))
        );
        assert!(labels.contains(&Locale::Fr.strings().menu.quit.to_owned()));
        assert_eq!(tray_action("open"), Some(TrayAction::Open));
        assert_eq!(tray_action("quit"), Some(TrayAction::Quit));
        assert_eq!(tray_action("forward-f1"), None);
    }
}
