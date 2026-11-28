use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use crate::glide::GLIDE;

use gpui::{
    AppContext, Bounds, Context, Entity, KeyDownEvent, KeyUpEvent, Keystroke, Pixels, Point,
    Render, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, Window, point, px, size,
};

/// A test window under gpui-base's root, as the app's windows are: Tab moves the focus and dialogs trap it.
pub(crate) fn rooted<V: Render + 'static>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) -> (Entity<V>, &mut VisualTestContext) {
    cx.update(crate::init);

    let made: Rc<RefCell<Option<Entity<V>>>> = Rc::default();
    let keep = made.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| build(window, cx));

        keep.replace(Some(view.clone()));
        gpui_base::Root::new(view, window, cx)
    });

    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();

    let view = made
        .borrow_mut()
        .take()
        .unwrap_or_else(|| panic!("the window builds its view"));

    (view, cx)
}

/// The widths the narrow-window audit draws at: a narrow pane, a page beside the widest sidebar, a half screen,
/// the app's minimum window.
pub(crate) const WIDTHS: [f32; 4] = [560., 620., 720., 940.];

/// The window at `width`, laid out again.
pub(crate) fn at_width(width: f32, cx: &mut VisualTestContext) {
    cx.simulate_resize(size(px(width), px(800.)));
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

pub(crate) fn drawn(selector: &'static str, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

/// Notches of a mouse wheel over `at`, through the window's own event path, and the glide they start run out;
/// positive `notches` scroll down.
pub(crate) fn wheel(at: Point<Pixels>, notches: f32, cx: &mut VisualTestContext) {
    notch(at, notches, cx);
    glide_out(cx);
}

/// Notches of a mouse wheel over `at`, the glide they start left running.
pub(crate) fn notch(at: Point<Pixels>, notches: f32, cx: &mut VisualTestContext) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., -notches)),
        ..Default::default()
    });
    cx.run_until_parked();
}

/// One frame `millis` later, as the display would draw it; how many frames had been asked for.
pub(crate) fn frame(millis: u64, cx: &mut VisualTestContext) -> usize {
    cx.executor().advance_clock(Duration::from_millis(millis));

    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));

    cx.update(|window, _| window.refresh());
    cx.run_until_parked();

    asked
}

/// Frames at 60 Hz for as long as a glide lasts, and one more; the scrollbar's fade runs on the wall clock, so
/// counting the frames asked for would never see the page at rest.
pub(crate) fn glide_out(cx: &mut VisualTestContext) {
    let frames = GLIDE.as_millis() as u64 / FRAME_MILLIS + 2;

    for _ in 0..frames {
        frame(FRAME_MILLIS, cx);
    }
}

pub(crate) const FRAME_MILLIS: u64 = 16;

/// A precise vertical scroll over `at`, as a smooth-scrolling mouse or a trackpad sends; positive `dy` scrolls down.
pub(crate) fn wheel_pixels(at: Point<Pixels>, dy: f32, cx: &mut VisualTestContext) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(-dy))),
        ..Default::default()
    });
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

/// Half a pixel of slack: layout rounds to device pixels.
const SLACK: f32 = 0.5;

pub(crate) fn assert_inside(outer: Bounds<Pixels>, inner: Bounds<Pixels>, what: &str) {
    let slack = px(SLACK);

    assert!(
        inner.left() >= outer.left() - slack
            && inner.top() >= outer.top() - slack
            && inner.right() <= outer.right() + slack
            && inner.bottom() <= outer.bottom() + slack,
        "{what}: {inner:?} leaves {outer:?}"
    );
}

pub(crate) fn assert_apart(one: Bounds<Pixels>, other: Bounds<Pixels>, what: &str) {
    let overlap = one.intersect(&other);

    assert!(
        overlap.size.width <= px(SLACK) || overlap.size.height <= px(SLACK),
        "{what}: {one:?} overlaps {other:?}"
    );
}

/// A key pressed and released: gpui-base controls act on the release, which `simulate_keystrokes` never sends.
pub(crate) fn press(key: &'static str, cx: &mut VisualTestContext) {
    let keystroke = Keystroke::parse(key).unwrap_or_else(|error| panic!("{error}"));

    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    cx.run_until_parked();
}
