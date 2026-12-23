//! Draws the real screens with GPUI's headless Metal renderer: no window is ever shown.
//! `cargo test -p pupitre-desktop screenshots -- --ignored` writes PNGs to `target/screenshots`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use gpui::{AnyWindowHandle, AppContext, Entity, HeadlessAppContext, Render, px, size};
use serde_json::json;
use terminal::settings::TerminalSettings;
use terminal::view::TerminalView;
use ui::{Appearance, Theme};

use crate::demo;
use crate::i18n::Locale;
use crate::memory::remember;
use crate::stores::machine_history::MachineHistory;
use crate::stores::navigation::{Navigation, ProjectTab, View};
use crate::stores::restarts;
use crate::stores::snapshot::Snapshot;
use crate::testing;
use crate::views::Gallery;
use crate::views::project::{ProjectPage, page};
use crate::views::shell::Shell;
use crate::views::terminals::{ConsoleTarget, Consoles};

const BENCHMARK_LINES: usize = 100_000;
/// Electron's `minWidth`.
const NARROW: f32 = 940.;
/// About 600 px of the default face's lines.
const SCROLL_STEP: i32 = 36;

/// CoreText measures and Metal draws, off any window: the platform itself is never created.
pub fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

fn folder() -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/screenshots");

    std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
    folder
}

fn draw(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap_or_else(|error| panic!("{error}"));
}

pub fn capture(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) {
    draw(cx, window);

    let image = cx
        .capture_screenshot(window)
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    let path = folder().join(format!("{name}.png"));

    image
        .save(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
}

pub fn both_themes(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) {
    for (appearance, suffix) in [(Appearance::Light, "light"), (Appearance::Dark, "dark")] {
        cx.update(|cx| Theme::apply(appearance, cx));
        capture(cx, window, &format!("{name}-{suffix}"));
    }
}

/// Under gpui-base's root, as the app's windows are.
pub fn open<V: Render + 'static>(
    cx: &mut HeadlessAppContext,
    width: f32,
    height: f32,
    build: impl FnOnce(&mut gpui::Window, &mut gpui::App) -> Entity<V>,
) -> AnyWindowHandle {
    let window = cx
        .open_window(size(px(width), px(height)), |window, cx| {
            let view = build(window, cx);

            cx.new(|cx| gpui_base::Root::new(view, window, cx))
        })
        .unwrap_or_else(|error| panic!("{error}"));

    cx.simulate_window_scale_factor_change(window.into(), 2.);

    window.into()
}

/// The whole window on the demo fleet, the atelier's recording shown, on `view`.
pub fn shell_on(cx: &mut HeadlessAppContext, locale: Locale, view: View) -> AnyWindowHandle {
    shell_sized(cx, locale, view, 1280.)
}

/// At Electron's smallest window, where headers wrap and grids fold.
pub fn shell_narrow(cx: &mut HeadlessAppContext, locale: Locale, view: View) -> AnyWindowHandle {
    shell_sized(cx, locale, view, NARROW)
}

fn shell_sized(
    cx: &mut HeadlessAppContext,
    locale: Locale,
    view: View,
    width: f32,
) -> AnyWindowHandle {
    cx.update(|cx| {
        testing::app(locale, cx);
        testing::show_recording("demo-atelier", cx);
        Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(view, cx));
    });

    open(cx, width, 840., |_, cx| cx.new(Shell::new))
}

/// Every page of the router at the narrowest window, in French, whose words are the longest.
#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_narrow() {
    for view in View::ALL {
        if view == View::Project {
            continue;
        }

        let mut cx = headless();
        let window = shell_narrow(&mut cx, Locale::Fr, view);

        capture(&mut cx, window, &format!("narrow-{}", view.slug()));
    }

    let mut cx = headless();
    let window = shell_narrow(&mut cx, Locale::Fr, View::Dashboard);
    let page = project_page(&mut cx, "intranet");

    cx.update(|cx| page.update(cx, |page, cx| page.set_tab(ProjectTab::Overview, cx)));
    capture(&mut cx, window, "narrow-project");
}

fn project_page(cx: &mut HeadlessAppContext, project: &str) -> Entity<ProjectPage> {
    let git =
        demo::recording("demo-atelier").and_then(|recording| recording.git.get(project).cloned());

    cx.update(|cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.select(project, cx));

        let page = page(cx).unwrap_or_else(|| panic!("no page for {project}"));

        if let Some(git) = git {
            page.update(cx, |page, cx| page.show_git(git, cx));
        }

        page
    })
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_dashboard() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Dashboard);

    both_themes(&mut cx, window, "dashboard");
}

const BEATS: u64 = 300;

/// A quarter of an hour of the atelier as the beat reads it, switched away for two minutes, the processor `busy` at its end.
fn quarter_hour(machine: &contract::Machine, busy: bool) -> MachineHistory {
    let now = SystemTime::now();
    let mut history = MachineHistory::default();

    for beat in (0..BEATS).filter(|beat| !(90..130).contains(beat)) {
        let along = beat as f64;
        let wave = (along / 16.).sin() * 0.6 + (along / 5.).sin() * 0.2 + (along * 1.9).sin() * 0.1;
        let late = busy && beat > BEATS - 40;
        let mut machine = machine.clone();

        machine.cpu_percent = Some(if late {
            95. + wave * 3.
        } else {
            24. + wave * 20.
        });
        machine.ram_used_mb =
            (machine.ram_total_mb as f64 * if late { 0.955 } else { 0.42 + wave * 0.05 }) as u64;
        history.push(now - Duration::from_secs((BEATS - 1 - beat) * 3), &machine);
    }

    history
}

fn show_quarter_hour(cx: &mut HeadlessAppContext, busy: bool) {
    let mut snapshot = demo::recording("demo-atelier")
        .unwrap_or_else(|| panic!("no recording"))
        .snapshot;
    let history = quarter_hour(&snapshot.machine, busy);

    if let Some(last) = history.last() {
        snapshot.machine.cpu_percent = last.cpu_percent;
        snapshot.machine.ram_used_mb = last.ram_used_mb;
    }

    cx.update(|cx| {
        Snapshot::get(cx).update(cx, |held, cx| {
            held.show("demo-atelier", snapshot, cx);
            held.remember("demo-atelier", history, cx);
        });
    });
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_dashboard_charts() {
    for width in testing::WIDTHS {
        for (busy, state) in [(false, "calm"), (true, "busy")] {
            let mut cx = headless();
            let window = shell_sized(&mut cx, Locale::Fr, View::Dashboard, width);

            show_quarter_hour(&mut cx, busy);
            both_themes(&mut cx, window, &format!("dashboard-{state}-{width}"));

            if width == testing::WIDTHS[2] {
                cx.update_window(window, |_, window, cx| {
                    let over = gpui::MouseMoveEvent {
                        position: gpui::point(px(900.), px(480.)),
                        pressed_button: None,
                        modifiers: gpui::Modifiers::none(),
                    };

                    window.dispatch_event(gpui::PlatformInput::MouseMove(over), cx);
                })
                .unwrap_or_else(|error| panic!("{error}"));
                both_themes(&mut cx, window, &format!("dashboard-{state}-hover"));
            }
        }
    }

    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Dashboard);

    cx.update(|cx| {
        let mut snapshot = demo::recording("demo-atelier")
            .unwrap_or_else(|| panic!("no recording"))
            .snapshot;

        snapshot.machine.cpu_percent = None;
        Snapshot::get(cx).update(cx, |held, cx| held.show("demo-atelier", snapshot, cx));
    });
    both_themes(&mut cx, window, "dashboard-older-agent");
}

/// The screen a restarting server gives way to, then the same once it takes too long.
#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_restarting() {
    for (locale, width, name) in [
        (Locale::En, 1280., "restarting"),
        (Locale::Fr, NARROW, "restarting-narrow-fr"),
    ] {
        let mut cx = headless();
        let window = shell_sized(&mut cx, locale, View::Services, width);

        cx.update(|cx| restarts::begin("demo-atelier", Some(500_000), cx));
        cx.background_executor()
            .advance_clock(Duration::from_secs(2));
        testing::settle(cx.background_executor());
        both_themes(&mut cx, window, name);

        for _ in 0..130 {
            cx.background_executor()
                .advance_clock(Duration::from_secs(2));
            testing::settle(cx.background_executor());
        }

        both_themes(&mut cx, window, &format!("{name}-late"));
    }
}

/// One folder open, one folded over a failed project, one folded around the project on screen.
#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_sidebar_folders() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::Fr, View::Dashboard);
    let mut snapshot = demo::recording("demo-atelier")
        .unwrap_or_else(|| panic!("no recording"))
        .snapshot;

    for (project, dir) in snapshot.projects.iter_mut().zip([
        "acme/flyleaf-api",
        "studio-with-a-rather-long-name/web/intranet",
        "flyleaf/billing-worker",
        "flyleaf/vite-starter",
    ]) {
        project.dir = dir.to_owned();
    }

    cx.update(|cx| {
        Snapshot::get(cx).update(cx, |held, cx| held.show("demo-atelier", snapshot, cx));
        remember(
            cx,
            [(
                "sidebarFoldedFolders",
                json!({ "demo-atelier": ["flyleaf", "studio-with-a-rather-long-name/web"] }),
            )],
        );
    });
    project_page(&mut cx, "intranet");
    both_themes(&mut cx, window, "sidebar-folders");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_services() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::Fr, View::Services);

    both_themes(&mut cx, window, "services");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_project_overview() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Dashboard);

    project_page(&mut cx, "intranet");
    both_themes(&mut cx, window, "overview-intranet");

    project_page(&mut cx, "flyleaf-api");
    both_themes(&mut cx, window, "overview-flyleaf-api");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_project_console() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::Fr, View::Dashboard);
    let page = project_page(&mut cx, "flyleaf-api");
    let history = demo::recorded_history("demo-atelier", "flyleaf-api", "flyleaf-api");

    assert!(history.len() > 20_000);

    let console = console_view(&mut cx, window, &page, "flyleaf-api");

    cx.update(|cx| console.update(cx, |view, cx| view.feed(&journal(&history), cx)));

    both_themes(&mut cx, window, "console-flyleaf-api");

    let rows = cx.update(|cx| console.read(cx).screen().size().rows);

    assert!(rows > 20, "the console fills its pane, not {rows} rows");
}

/// The project's Console tab drawn once, so it opens its window, then the terminal it shows.
fn console_view(
    cx: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    page: &Entity<ProjectPage>,
    project: &str,
) -> Entity<TerminalView> {
    cx.update(|cx| page.update(cx, |page, cx| page.open_console(project, cx)));
    draw(cx, window);

    let target = ConsoleTarget {
        server: "demo-atelier".to_owned(),
        project: project.to_owned(),
        process: project.to_owned(),
    };

    cx.update(|cx| {
        let consoles = Consoles::get(cx);

        consoles.update(cx, |consoles, cx| consoles.show_live(&target.id(), cx));
        consoles
            .read(cx)
            .tab(&target.id())
            .map(|tab| tab.read(cx).view().clone())
            .unwrap_or_else(|| panic!("no console for {project}"))
    })
}

/// A reset, then the lines as a terminal receives them.
fn journal(lines: &[String]) -> Vec<u8> {
    let mut bytes = b"\x1bc".to_vec();

    for line in lines {
        bytes.extend_from_slice(line.as_bytes());
        bytes.extend_from_slice(b"\r\n");
    }

    bytes
}

/// The owner's scroll benchmark: frame cost with 100k lines kept, at the tail and scrolled into the middle.
#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_journal_frame_time() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Dashboard);
    let page = project_page(&mut cx, "flyleaf-api");
    let history = demo::recorded_history("demo-atelier", "flyleaf-api", "flyleaf-api");
    let lines: Vec<String> = history
        .iter()
        .cycle()
        .take(BENCHMARK_LINES)
        .cloned()
        .collect();

    let console = console_view(&mut cx, window, &page, "flyleaf-api");
    let settings = TerminalSettings {
        scrollback: BENCHMARK_LINES,
        ..TerminalSettings::default()
    };

    cx.update(|cx| console.update(cx, |view, cx| view.set_settings(settings, cx)));

    let started = std::time::Instant::now();

    cx.update(|cx| console.update(cx, |view, cx| view.feed(&journal(&lines), cx)));

    let taken = started.elapsed();
    let mut frames = Vec::new();

    for step in 0..60 {
        cx.update(|cx| {
            console.update(cx, |view, _| {
                view.screen_mut()
                    .scroll(if step < 30 { SCROLL_STEP } else { -SCROLL_STEP })
            });
        });

        let drawn = std::time::Instant::now();

        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap_or_else(|error| panic!("{error}"));

        frames.push(drawn.elapsed());
    }

    frames.sort();
    eprintln!(
        "100k lines taken in {taken:?}; frame median {:?}, worst {:?}",
        frames[frames.len() / 2],
        frames[frames.len() - 1]
    );

    capture(&mut cx, window, "console-100k-scrolled");
}

/// The gallery at rest, entrances already played, at one to one: twice its height passes Metal's 16384 px texture limit.
fn gallery(cx: &mut HeadlessAppContext, width: f32, height: f32) -> AnyWindowHandle {
    cx.update(|cx| {
        ui::init(cx);
        cx.set_global(Locale::En);
        cx.set_reduce_motion(true);
    });

    let window = open(cx, width, height, |_, cx| cx.new(|_| Gallery::new()));

    cx.simulate_window_scale_factor_change(window, 1.);
    window
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_gallery() {
    let mut cx = headless();
    let window = gallery(&mut cx, 1280., 14000.);

    both_themes(&mut cx, window, "gallery");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_gallery_narrow() {
    let mut cx = headless();

    for width in [560., 720.] {
        let window = gallery(&mut cx, width, 16000.);

        both_themes(&mut cx, window, &format!("gallery-{width}"));
    }
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_gallery_zoomed() {
    let mut cx = headless();

    for zoom in [0.8, 1., 1.25, 1.5] {
        let window = gallery(&mut cx, 1280., 6000.);

        cx.update(|cx| ui::scale::set(zoom, cx));
        cx.run_until_parked();
        both_themes(&mut cx, window, &format!("gallery-zoom-{zoom}"));
    }
    cx.update(|cx| ui::scale::set(1., cx));
}
