//! The tray, on screen for the whole run, and the app without a window (Electron's background mode), which the tray
//! holds while the laptop's agents or a kept forward still need it. Own folder only: a test never builds a tray.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use contract::Machine;
use futures::StreamExt;
use gpui::{App, AppContext, Entity, Global};
use integration::{BackgroundMode, LastWindow, on_last_window_closed, subscribe_power};
use system::{
    BackgroundNeeds, NativeTray, PowerEvent, PowerWatch, SystemDock, Tray, TrayAction, TrayForward,
    TrayLine, TrayWords, tray_action, tray_entries, tray_lines,
};

use crate::format::{percent, since, used_of};
use crate::i18n::{Locale, Strings, fill, spoken};
use crate::runtime::Runtime;
use crate::stores::account::AccountArea;
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::forwards::store::Forwards;

/// The tray's clicks are polled: the system tray has no callback into GPUI's loop.
const POLL: Duration = Duration::from_millis(250);
const TITLE: &str = "title";
/// The tray's figures say their age past a minute: it is worded again even when nothing new was read.
const REWORDED: Duration = Duration::from_secs(30);
/// A figure read within the minute is the current one.
const CURRENT: Duration = Duration::from_secs(60);
const MB_PER_GB: f64 = 1024.;

/// No window is open: a session that nothing uses closes after its idle minute.
#[derive(Clone, Default)]
pub struct Resting(pub Arc<AtomicBool>);

impl Global for Resting {}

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
        go_to_tray(cx);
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

/// When the figures were read, and whether the server answered since.
struct Reached {
    age: Duration,
    lost: bool,
}

fn server_line(server: &str, reached: &Reached, locale: Locale) -> String {
    let words = &locale.strings().menu;

    if !reached.lost && reached.age < CURRENT {
        return server.to_owned();
    }

    let now = SystemTime::now();
    let since = since(locale, now.checked_sub(reached.age).unwrap_or(now), now);

    fill(
        if reached.lost {
            words.tray_unreached
        } else {
            words.tray_read
        },
        &[("server", server), ("since", &since)],
    )
}

/// The server on screen, then its processor, its memory and its disk; never an old figure without its age.
fn machine_lines(
    machine: &Machine,
    server: &str,
    reached: &Reached,
    locale: Locale,
) -> Vec<TrayLine> {
    let words = &locale.strings().menu;
    let gb = |mb: u64| mb as f64 / MB_PER_GB;
    let line = |id: &str, label: String| TrayLine::Item {
        id: id.to_owned(),
        label,
        enabled: false,
    };
    let valued = |id: &str, text: &str, value: String| line(id, fill(text, &[("value", &value)]));

    let processor = machine
        .cpu_percent
        .map(|share| valued("processor", words.tray_processor, percent(locale, share)));
    let memory = used_of(locale, gb(machine.ram_used_mb), gb(machine.ram_total_mb));
    let storage = used_of(
        locale,
        machine.disk_total_gb - machine.disk_free_gb,
        machine.disk_total_gb,
    );

    [line("machine", server_line(server, reached, locale))]
        .into_iter()
        .chain(processor)
        .chain([
            valued("memory", words.tray_memory, memory),
            valued("storage", words.tray_storage, storage),
            TrayLine::Separator,
        ])
        .collect()
}

/// Nothing before a first reading, nor behind the gate, which forgets every reading.
fn active_machine(cx: &App) -> Vec<TrayLine> {
    let servers = Servers::get(cx).read(cx);
    let snapshot = Snapshot::get(cx).read(cx);
    let active = servers.active();
    let (Some(server), Some(held), Some(last)) = (
        servers.server(),
        snapshot.of(active),
        snapshot.history(active).and_then(|history| history.last()),
    ) else {
        return Vec::new();
    };
    let reached = Reached {
        age: last.at.elapsed().unwrap_or_default(),
        lost: snapshot.is_stale(active),
    };

    machine_lines(&held.machine, &server.name, &reached, spoken())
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
    let mut worded = active_machine(cx);

    worded.extend(tray_lines(
        &tray_entries(agents, &forwards),
        &Words(strings),
    ));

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

/// With no window, the beat slows down and the sessions nothing uses close; a window brings both back.
fn rest(resting: bool, cx: &mut App) {
    if let Some(held) = cx.try_global::<Resting>() {
        held.0.store(resting, Ordering::SeqCst);
    }

    if resting {
        Runtime::client(cx).rest();
    }

    Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.set_watched(!resting, cx));
}

fn on_tray(
    show: impl FnOnce(&mut BackgroundMode<NativeTray, SystemDock>, &[TrayLine]) -> Result<(), String>,
    cx: &mut App,
) {
    let Some(held) = cx.try_global::<Held>().map(|held| held.0.clone()) else {
        return;
    };
    let shown = lines(cx);

    held.update(cx, |background, _| {
        if let Err(error) = show(&mut background.mode, &shown) {
            log::error!("the tray did not show: {error}");
        }
    });
}

/// No window is left: the app rests, and only the tray gives it back.
fn go_to_tray(cx: &mut App) {
    rest(true, cx);
    on_tray(BackgroundMode::enter, cx);
}

/// A forward or the server's figures change the tray's lines, window or not.
fn repaint(cx: &mut App) {
    on_tray(BackgroundMode::paint, cx);
}

/// Brings a window to the front: the dock, the tray's Open, and an approval that needs the owner's answer.
pub fn bring_back(cx: &mut App) {
    rest(false, cx);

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

    // One put away in the dock does not come back with the app alone.
    if let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) {
        let _ = window.update(cx, |_, window, _| window.activate_window());
    }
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
                    Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.freshen(cx));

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
/// their state.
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

    cx.observe(&forwards, |_, cx| repaint(cx)).detach();
}

/// A start with no window (a login with something to hold) goes straight to the tray.
pub fn hold_without_window(cx: &mut App) {
    if cx.windows().is_empty() {
        log::info!("start: held in the tray");
        go_to_tray(cx);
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
    cx.observe(&Snapshot::get(cx), |_, cx| repaint(cx)).detach();
    repaint(cx);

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
            LastWindow::Background => go_to_tray(cx),
        }
    })
    .detach();

    cx.spawn(async move |cx| {
        let mut polls = 0;

        loop {
            cx.background_executor().timer(POLL).await;
            polls += 1;

            let (clicked, approached) = cx.update(|cx| {
                background.update(cx, |background, _| {
                    let tray = &mut background.mode.tray;

                    (tray.clicked(), tray.approached())
                })
            });

            if approached {
                cx.update(|cx| {
                    Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.freshen(cx));
                });
            }

            if approached || POLL * polls >= REWORDED {
                polls = 0;
                cx.update(repaint);
            }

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
    use crate::demo;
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

    fn machine(cpu: Option<f64>) -> Machine {
        let mut machine = demo::recording("demo-atelier")
            .unwrap_or_else(|| panic!("no recording"))
            .snapshot
            .machine;

        machine.cpu_percent = cpu;
        machine.ram_used_mb = 12_698;
        machine.ram_total_mb = 32_768;
        machine.disk_total_gb = 512.;
        machine.disk_free_gb = 302.;
        machine
    }

    fn labels(lines: &[TrayLine]) -> Vec<&str> {
        lines
            .iter()
            .filter_map(|line| match line {
                TrayLine::Item { label, enabled, .. } => {
                    assert!(!enabled, "a figure is not a button");
                    Some(label.as_str())
                }
                TrayLine::Separator => None,
            })
            .collect()
    }

    #[test]
    fn the_tray_opens_on_the_figures_of_the_server_on_screen() {
        let current = Reached {
            age: Duration::from_secs(20),
            lost: false,
        };

        assert_eq!(
            labels(&machine_lines(
                &machine(Some(23.4)),
                "Atelier",
                &current,
                Locale::En
            )),
            [
                "Atelier",
                "Processor 23%",
                "Memory 12.4 / 32 GB",
                "Storage 210 / 512 GB"
            ]
        );
        assert_eq!(
            labels(&machine_lines(
                &machine(None),
                "Atelier",
                &current,
                Locale::Fr
            )),
            ["Atelier", "Mémoire 12,4 / 32 Go", "Stockage 210 / 512 Go"],
            "an older agent does not say its processor"
        );
    }

    #[test]
    fn an_old_figure_says_its_age() {
        let said = |age: u64, lost: bool| {
            server_line(
                "Atelier",
                &Reached {
                    age: Duration::from_secs(age),
                    lost,
                },
                Locale::En,
            )
        };

        assert_eq!(said(59, false), "Atelier");
        assert_eq!(said(240, false), "Atelier · read 4 min ago");
        assert_eq!(said(240, true), "Atelier · not answering, read 4 min ago");
    }

    #[gpui::test]
    fn the_tray_shows_figures_only_once_read_and_never_behind_the_gate(cx: &mut TestAppContext) {
        cx.update(|cx| {
            testing::app(Locale::En, cx);
            assert!(active_machine(cx).is_empty(), "nothing was read yet");

            testing::show_recording("demo-atelier", cx);
            assert!(!active_machine(cx).is_empty());
        });

        cx.update(|cx| {
            AccountArea::get(cx).update(cx, |area, cx| area.hold_gate(false, cx));
        });
        testing::settle(&cx.executor());
        cx.update(|cx| assert!(active_machine(cx).is_empty()));
    }

    #[gpui::test]
    fn the_beat_slows_down_without_a_window_and_a_window_brings_it_back(cx: &mut TestAppContext) {
        cx.update(|cx| {
            testing::app(Locale::En, cx);
            cx.set_global(Resting::default());
            rest(true, cx);

            assert!(cx.global::<Resting>().0.load(Ordering::SeqCst));
            assert!(!Snapshot::get(cx).read(cx).watched());

            bring_back(cx);

            assert!(!cx.global::<Resting>().0.load(Ordering::SeqCst));
            assert!(Snapshot::get(cx).read(cx).watched());
        });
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
