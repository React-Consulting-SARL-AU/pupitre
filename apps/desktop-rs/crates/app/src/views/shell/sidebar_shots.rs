//! A row held in the air on each surface the reader orders: `cargo test -p pupitre-desktop sidebar_shots -- --ignored`.

use std::time::Duration;

use gpui::{
    AnyWindowHandle, HeadlessAppContext, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, Point, point, px,
};
use serde_json::json;
use terminal::run::TabKind;

use crate::demo;
use crate::i18n::Locale;
use crate::memory::remember;
use crate::screenshots::{both_themes, headless, shell_on};
use crate::stores::navigation::View;
use crate::stores::snapshot::Snapshot;
use crate::views::terminals::{RenamedIn, Row, Terminals};

type At = (f32, f32);

fn at((x, y): At) -> Point<gpui::Pixels> {
    point(px(x), px(y))
}

fn send(cx: &mut HeadlessAppContext, window: AnyWindowHandle, event: impl Into<PlatformInput>) {
    let event = event.into();

    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.draw(cx).clear(cx);
        window.dispatch_event(event, cx);
    })
    .unwrap_or_else(|error| panic!("{error}"));
}

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, button: MouseButton, place: At) {
    send(
        cx,
        window,
        PlatformInput::MouseDown(MouseDownEvent {
            position: at(place),
            button,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        }),
    );
}

fn release(cx: &mut HeadlessAppContext, window: AnyWindowHandle, button: MouseButton, place: At) {
    send(
        cx,
        window,
        PlatformInput::MouseUp(MouseUpEvent {
            position: at(place),
            button,
            modifiers: Modifiers::none(),
            click_count: 1,
        }),
    );
}

fn hold(cx: &mut HeadlessAppContext, window: AnyWindowHandle, from: At, to: At) {
    press(cx, window, MouseButton::Left, from);

    for place in [(from.0 + 4., from.1 + 4.), to] {
        send(
            cx,
            window,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at(place),
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::none(),
            }),
        );
    }
}

fn sorted(cx: &mut HeadlessAppContext) {
    let mut snapshot = demo::recording("demo-atelier")
        .unwrap_or_else(|| panic!("no recording"))
        .snapshot;

    for (project, dir) in snapshot.projects.iter_mut().zip([
        "acme/flyleaf-api",
        "acme/intranet",
        "studio/billing-worker",
        "studio/vite-starter",
    ]) {
        project.dir = dir.to_owned();
    }

    cx.update(|cx| {
        Snapshot::get(cx).update(cx, |held, cx| held.show("demo-atelier", snapshot, cx));
    });
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_sidebar_drag_pages() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::Fr, View::Dashboard);

    hold(&mut cx, window, (90., 243.), (110., 158.));
    both_themes(&mut cx, window, "sidebar-drag-page");

    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::Fr, View::Dashboard);

    cx.update(|cx| {
        remember(
            cx,
            [(
                "sidebarPages",
                json!({
                    "shown": ["dashboard", "services", "files", "access", "activity", "backups"],
                    "more": []
                }),
            )],
        );
    });
    hold(&mut cx, window, (90., 243.), (110., 398.));
    both_themes(&mut cx, window, "sidebar-drag-into-more");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_sidebar_drag_projects() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Dashboard);

    sorted(&mut cx);
    hold(&mut cx, window, (90., 414.), (120., 530.));
    both_themes(&mut cx, window, "sidebar-drag-project-refused");

    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::Fr, View::Dashboard);

    sorted(&mut cx);
    hold(&mut cx, window, (90., 484.), (120., 372.));
    both_themes(&mut cx, window, "sidebar-drag-folder");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_sidebar_drag_terminals() {
    let mut cx = headless();

    cx.allow_parking();

    let window = shell_on(&mut cx, Locale::Fr, View::Terminals);
    let store = cx.update(Terminals::get);

    cx.update(|cx| {
        store.update(cx, |store, cx| {
            let ids: Vec<String> = (0..3)
                .map(|_| store.open(None, TabKind::Shell, None, cx))
                .collect();

            store.rename(&ids[1], "logs api", cx);
        });
    });

    for _ in 0..20 {
        cx.advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }

    hold(&mut cx, window, (90., 700.), (120., 625.));
    both_themes(&mut cx, window, "sidebar-drag-terminal");
    release(&mut cx, window, MouseButton::Left, (600., 600.));

    hold(&mut cx, window, (300., 160.), (520., 160.));
    both_themes(&mut cx, window, "terminals-drag-tab");
    release(&mut cx, window, MouseButton::Left, (600., 600.));

    let named = cx.update(|cx| store.read(cx).group(None, Row::Shell)[1].id.clone());

    cx.update_window(window, |_, window, cx| {
        store.update(cx, |store, cx| {
            store.start_rename(&named, RenamedIn::Sidebar, window, cx);
        });
    })
    .unwrap_or_else(|error| panic!("{error}"));
    both_themes(&mut cx, window, "sidebar-terminal-rename");
    cx.update(|cx| store.update(cx, |store, cx| store.cancel_rename(cx)));

    press(&mut cx, window, MouseButton::Right, (90., 660.));
    release(&mut cx, window, MouseButton::Right, (90., 660.));
    both_themes(&mut cx, window, "sidebar-terminal-menu");
}
