//! Paints the terminal with GPUI's headless Metal renderer: no window is ever shown.
//! `cargo test -p pupitre-terminal --release --test paint -- --ignored --nocapture` prints the paint costs and writes PNGs.
#![cfg(target_os = "macos")]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext, Entity, HeadlessAppContext, px, size};
use pupitre_terminal::screen::{Screen, Size};
use pupitre_terminal::selection::Granularity;
use pupitre_terminal::settings::TerminalSettings;
use pupitre_terminal::view::TerminalView;
use ui::{Appearance, Theme};

const FRAMES: u32 = 60;

fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

fn draw(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap_or_else(|error| panic!("{error}"));
}

fn full_screen(seed: usize) -> Vec<u8> {
    let mut bytes = b"\x1b[H".to_vec();

    for line in 0..60 {
        let text: String = (0..200)
            .map(|column| char::from(b'!' + ((line + column + seed) % 90) as u8))
            .collect();

        bytes.extend_from_slice(
            format!(
                "\x1b[{};1H\x1b[3{}m{}\x1b[1m{}\x1b[0m",
                line + 1,
                line % 8,
                &text[..100],
                &text[100..]
            )
            .as_bytes(),
        );
    }

    bytes
}

fn timed(
    cx: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &Entity<TerminalView>,
    change: impl Fn(&mut TerminalView, u32),
) -> (Duration, usize) {
    let started = Instant::now();
    let mut shaped = 0;

    for frame in 0..FRAMES {
        cx.update(|cx| view.update(cx, |view, _| change(view, frame)));
        draw(cx, window);
        shaped += cx.update(|cx| view.read(cx).rows_shaped_last_frame());
    }

    (started.elapsed() / FRAMES, shaped / FRAMES as usize)
}

fn save(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) {
    let image = cx
        .capture_screenshot(window)
        .unwrap_or_else(|error| panic!("{error}"));
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/screenshots");

    std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
    image
        .save(folder.join(format!("{name}.png")))
        .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
#[ignore = "measurement on the headless Metal renderer, run with --release"]
fn paint_costs_of_a_200_by_60_terminal() {
    let mut cx = headless();

    cx.update(|cx| {
        ui::init(cx);
        Theme::apply(Appearance::Dark, cx);
    });

    let mut screen = Screen::new(Size {
        cols: 200,
        rows: 60,
    });

    for line in 0..2000 {
        screen.feed(format!("history line {line}\r\n").as_bytes());
    }

    screen.feed(&full_screen(0));

    let mut view = None;
    let window: AnyWindowHandle = cx
        .open_window(size(px(1560.), px(1020.)), |_, cx| {
            let entity = cx.new(|cx| TerminalView::new(screen, TerminalSettings::default(), cx));

            view = Some(entity.clone());

            entity
        })
        .unwrap_or_else(|error| panic!("{error}"))
        .into();
    let view = view.unwrap_or_else(|| panic!("the window built no view"));

    cx.run_until_parked();
    draw(&mut cx, window);
    draw(&mut cx, window);

    let fitted = cx.update(|cx| view.read(cx).screen().size());
    let (full, full_rows) = timed(&mut cx, window, &view, |view, frame| {
        view.screen_mut().feed(&full_screen(frame as usize + 1));
    });
    let (typing, typing_rows) = timed(&mut cx, window, &view, |view, frame| {
        let key = char::from(b'a' + (frame % 26) as u8);

        view.screen_mut()
            .feed(format!("\x1b[60;{}H{key}", frame % 200 + 1).as_bytes());
    });
    let (scrolling, scrolling_rows) = timed(&mut cx, window, &view, |view, _| {
        view.screen_mut().scroll(1);
    });

    println!("grid {}x{}", fitted.cols, fitted.rows);
    println!("every row changed: {full:?} per frame ({full_rows} rows shaped)");
    println!("one key typed:     {typing:?} per frame ({typing_rows} rows shaped)");
    println!("scrolled a line:   {scrolling:?} per frame ({scrolling_rows} rows shaped)");

    cx.update(|cx| {
        view.update(cx, |view, _| {
            let screen = view.screen_mut();

            screen.scroll_to_bottom();
            screen.feed(
                "\x1b[2;1H\x1b[0m日本語のテキスト mixed with ASCII — https://example.test/a"
                    .as_bytes(),
            );
            screen.select(3, 3, false, Granularity::Line);
        });
    });
    draw(&mut cx, window);
    save(&mut cx, window, "terminal-200x60-dark");
}
