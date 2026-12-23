//! What every screen test starts from: the app's globals and stores on the demo fleet, with no channel at all.

use std::io::{BufRead, BufReader, Write};
use std::sync::Arc;
use std::time::Duration;

use agent_client::{AgentClient, ClientOptions, Launcher, Purpose, Refusal, Spawned};
use gpui::{
    App, AppContext, BackgroundExecutor, Bounds, Focusable, KeyDownEvent, KeyUpEvent, Keystroke,
    Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px, size,
};
use platform::{Origins, PlatformAddress};
use serde_json::{Value, json};

use crate::demo;
use crate::i18n::Locale;
use crate::memory::Memory;
use crate::runtime::{Runtime, Source};
use crate::stores::appearance::Appearance;
use crate::stores::channels::wire;
use crate::stores::navigation::{Navigation, View};
use crate::stores::snapshot::Snapshot;
use crate::stores::{self, Boot};
use crate::views::scaffold::{BAND, TITLE_MIN};
use crate::views::shell::{MAIN_PANEL, Shell};

/// No ssh in a screen test: every channel is refused, and the screens are fed from the recordings.
pub struct Nowhere;

impl Launcher for Nowhere {
    fn launch(&self, _: &str, _: Purpose) -> Result<Spawned, Refusal> {
        Err(Refusal::UnknownServer)
    }
}

/// Refuses as `Nowhere` does and counts every channel asked for, so a test can prove none was opened.
pub struct Counting(pub Arc<std::sync::atomic::AtomicUsize>);

impl Launcher for Counting {
    fn launch(&self, _: &str, _: Purpose) -> Result<Spawned, Refusal> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err(Refusal::UnknownServer)
    }
}

type Answers = Arc<dyn Fn(&str, &Value) -> Result<Value, Value> + Send + Sync>;

/// An agent in this process, every connection of it answered by one function: `Ok` the result, `Err` the refusal.
struct Answering(Answers);

impl Launcher for Answering {
    fn launch(&self, _: &str, _: Purpose) -> Result<Spawned, Refusal> {
        let pipe = || std::io::pipe().unwrap_or_else(|error| panic!("{error}"));
        let ((asked, stdin), (stdout, mut said)) = (pipe(), pipe());
        let answers = self.0.clone();

        std::thread::spawn(move || {
            for line in BufReader::new(asked).lines().map_while(Result::ok) {
                let request: Value = serde_json::from_str(&line).unwrap_or_default();
                let Some(cmd) = request["cmd"].as_str() else {
                    continue;
                };
                let id = &request["id"];
                let reply = match answers(cmd, &request["params"]) {
                    Ok(result) => json!({ "id": id, "ok": true, "result": result }),
                    Err(error) => json!({ "id": id, "ok": false, "error": error }),
                };

                if writeln!(said, "{reply}").is_err() {
                    return;
                }
            }
        });

        Ok(Spawned {
            stdin: Box::new(stdin),
            stdout: Box::new(stdout),
            stderr: Box::new(std::io::empty()),
            kill: Box::new(|| {}),
            reap: Box::new(|| {}),
        })
    }
}

/// The run's agent client replaced by one that `answers` for every server.
pub fn answered_by(
    answers: impl Fn(&str, &Value) -> Result<Value, Value> + Send + Sync + 'static,
    cx: &mut TestAppContext,
) {
    // The agent answers from its own threads, as ssh would.
    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.global_mut::<Runtime>().client = Arc::new(AgentClient::new(
            Arc::new(Answering(Arc::new(answers))),
            ClientOptions::default(),
        ));
    });
}

/// Settles until `done`: the executor alone cannot tell when a thread's answer lands.
pub fn wait(cx: &mut TestAppContext, mut done: impl FnMut(&mut TestAppContext) -> bool) {
    for _ in 0..500 {
        settle(&cx.executor());

        if done(cx) {
            return;
        }

        std::thread::sleep(Duration::from_millis(10));
    }

    panic!("the agent's answer never landed");
}

/// The run's agent client replaced by one that counts the channels it is asked to open.
pub fn count_channels(cx: &mut App) -> Arc<std::sync::atomic::AtomicUsize> {
    let launched = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    cx.global_mut::<Runtime>().client = Arc::new(AgentClient::new(
        Arc::new(Counting(launched.clone())),
        ClientOptions::default(),
    ));
    launched
}

/// A reserved name: a call that slips out of a test fails at once instead of reaching the platform.
fn nowhere_platform() -> PlatformAddress {
    PlatformAddress {
        packaged: false,
        origins: Origins {
            app: "https://platform.invalid".to_owned(),
            dev_tunnel: "https://tunnel.invalid".to_owned(),
            dev_console: "http://localhost:9".to_owned(),
        },
        asked: None,
        asked_for_agent: None,
    }
}

pub fn app(locale: Locale, cx: &mut App) {
    ui::init(cx);
    cx.set_global(Memory::for_the_run());
    Appearance::init(locale, Some(locale), cx);
    cx.set_global(Runtime {
        client: Arc::new(AgentClient::new(
            Arc::new(Nowhere),
            ClientOptions::default(),
        )),
        source: Source::Demo,
        ssh: std::path::PathBuf::from("ssh"),
        servers: Arc::new(std::sync::RwLock::new(demo::fleet().servers)),
        platform: nowhere_platform(),
        home: std::env::temp_dir().join(format!("pupitre-test-home-{}", std::process::id())),
    });
    let (_, channels) = wire();

    stores::init(
        Boot {
            fleet: demo::fleet(),
            store: None,
            channels,
        },
        cx,
    );
}

/// The shell in a window under gpui-base's root, as `boot` opens it, on the atelier's recording.
pub fn shell_window(locale: Locale, cx: &mut TestAppContext) -> &mut VisualTestContext {
    cx.update(|cx| {
        app(locale, cx);
        show_recording("demo-atelier", cx);
    });

    let (_, cx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(Shell::new);

        window.focus(&shell.read(cx).focus_handle(cx), cx);
        gpui_base::Root::new(shell, window, cx)
    });

    settle(&cx.executor());
    cx
}

/// More tasks than any screen needs to settle: past it, something reschedules itself on every turn.
const SETTLE_LIMIT: usize = 20_000;

/// `run_until_parked` with a bound: a task that wakes itself forever (a read started from a draw, a timer
/// that rearms at once) fails the test here instead of spinning a core.
pub fn settle(executor: &BackgroundExecutor) {
    for _ in 0..SETTLE_LIMIT {
        if !executor.tick() {
            return;
        }
    }

    panic!("still busy after {SETTLE_LIMIT} tasks: something reschedules itself on every turn");
}

/// A key pressed and released: gpui-base controls act on the release, which `simulate_keystrokes` never sends.
pub fn press(key: &'static str, cx: &mut VisualTestContext) {
    let keystroke = Keystroke::parse(key).unwrap_or_else(|error| panic!("{error}"));

    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    settle(&cx.executor());
}

/// The sidebar dragged by its edge as far as it goes, as a reader widening it does: the page keeps the least room.
pub fn widest_sidebar(cx: &mut VisualTestContext) {
    draw(cx);

    let main = cx
        .debug_bounds(MAIN_PANEL)
        .unwrap_or_else(|| panic!("no main panel drawn"));
    let edge = point(main.left(), main.top() + px(200.));
    let far = point(main.left() + px(400.), edge.y);

    cx.simulate_mouse_move(edge, None, Modifiers::none());
    cx.simulate_mouse_down(edge, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(edge.x + px(20.), edge.y),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_move(far, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(far, MouseButton::Left, Modifiers::none());
    draw(cx);

    let widened = cx
        .debug_bounds(MAIN_PANEL)
        .map(|main| main.left())
        .unwrap_or_default();

    assert!(
        widened > main.left(),
        "the sidebar did not widen: the page still starts at {widened:?}"
    );
}

/// One frame drawn after the work in flight settles, so `debug_bounds` reads what the reader sees.
pub fn draw(cx: &mut VisualTestContext) {
    settle(&cx.executor());
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

const FRAME: Duration = Duration::from_millis(16);

/// Comfortably past `ui`'s 120 ms wheel glide at 60 Hz.
const GLIDE_FRAMES: usize = 12;

/// Notches of a mouse wheel over `at`, through the window's own event path, then the frames that run its glide to
/// rest; positive `notches` scroll down.
pub fn wheel(at: Point<Pixels>, notches: f32, cx: &mut VisualTestContext) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., -notches)),
        ..ScrollEvent::default()
    });

    for _ in 0..GLIDE_FRAMES {
        cx.executor().advance_clock(FRAME);
        cx.update(|window, cx| window.simulate_next_frame(cx));
        draw(cx);
    }
}

/// Electron's smallest window (`minWidth`), then the widths a reader commonly gives it.
pub const WIDTHS: [f32; 4] = [940., 1200., 1440., 1600.];
const HEIGHT: f32 = 840.;
/// Half a pixel of rounding between two boxes is not an overlap.
const SLACK: f32 = 0.5;

/// Every screen passes this: at each width of `WIDTHS`, its header stays inside the window and its title block
/// never runs under its actions nor collapses. Returns what went wrong, one line per width. At a zoom, the window
/// is widened by it, so the page has the same room in design pixels.
pub fn width_matrix(view: View, cx: &mut VisualTestContext) -> Vec<String> {
    let mut problems = Vec::new();
    let zoom = cx.update(|_, cx| ui::scale::get(cx));

    cx.update(|_, cx| {
        Navigation::get(cx).update(cx, |navigation, cx| match view {
            View::Project => {
                let first = Snapshot::get(cx)
                    .read(cx)
                    .projects(Some("demo-atelier"))
                    .first()
                    .map(|project| project.name.clone());

                if let Some(first) = first {
                    navigation.select(&first, cx);
                }
            }
            other => navigation.go_to(other, cx),
        });
    });

    for design in WIDTHS {
        let width = design * zoom;

        cx.simulate_resize(size(px(width), px(HEIGHT * zoom)));
        settle(&cx.executor());
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        let band = cx.debug_bounds(BAND);
        let heading = cx.debug_bounds(ui::PAGE_HEADING);
        let actions = cx.debug_bounds(ui::PAGE_ACTIONS);
        let main = cx.debug_bounds(MAIN_PANEL);
        let slug = view.slug();

        match main {
            None => problems.push(format!("{slug} at {width}: no main panel drawn")),
            Some(main) if f32::from(main.right()) > width + SLACK => problems.push(format!(
                "{slug} at {width}: the main panel runs past the window ({:.0} px)",
                f32::from(main.right())
            )),
            Some(_) => {}
        }

        let Some(band) = band else {
            problems.push(format!("{slug} at {width}: no Screen header drawn"));
            continue;
        };

        if f32::from(band.right()) > width + SLACK {
            problems.push(format!(
                "{slug} at {width}: the header runs past the window ({:.0} px)",
                f32::from(band.right())
            ));
        }

        if let Some(heading) = heading {
            if f32::from(heading.size.width) + SLACK < TITLE_MIN * zoom {
                problems.push(format!(
                    "{slug} at {width}: the title block shrank to {:.0} px",
                    f32::from(heading.size.width)
                ));
            }

            if let Some(actions) = actions
                && heading.intersects(&actions)
                && f32::from(heading.intersect(&actions).size.width) > SLACK
                && f32::from(heading.intersect(&actions).size.height) > SLACK
            {
                problems.push(format!("{slug} at {width}: the actions overlap the title"));
            }

            if f32::from(heading.right()) > width + SLACK {
                problems.push(format!("{slug} at {width}: the title runs past the window"));
            }
        }

        if let Some(actions) = actions
            && f32::from(actions.right()) > width + SLACK
        {
            problems.push(format!(
                "{slug} at {width}: the actions run past the window"
            ));
        }
    }

    problems
}

/// The demo server's recorded snapshot, as if the beat had just brought it.
pub fn show_recording(server: &str, cx: &mut App) {
    let recording = demo::recording(server).unwrap_or_else(|| panic!("no recording of {server}"));

    Snapshot::get(cx).update(cx, |snapshot, cx| {
        snapshot.show(server, recording.snapshot, cx);
    });
}

/// Where a named row is drawn; its selector carries a name only the test knows.
pub fn row_bounds(selector: &str, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let name: &'static str = Box::leak(selector.to_owned().into_boxed_str());

    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

/// A row picked up at its centre and held over `to`, the button still down.
pub fn hold_over(selector: &str, to: Point<Pixels>, cx: &mut VisualTestContext) {
    draw(cx);

    let from = row_bounds(selector, cx).center();

    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(from.x + px(4.), from.y + px(4.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    draw(cx);
}

pub fn let_go(at: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    draw(cx);
}

/// The right-click menu of a row, then its line at `index`.
pub fn pick_in_menu(selector: &str, index: usize, cx: &mut VisualTestContext) {
    draw(cx);

    let at = row_bounds(selector, cx).center();

    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    draw(cx);

    let line = row_bounds(&format!("menu-line-{index}"), cx).center();

    cx.simulate_click(line, Modifiers::none());
    draw(cx);
}
