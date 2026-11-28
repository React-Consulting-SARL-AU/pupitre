use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, Axis, DispatchPhase, ElementId, HitboxBehavior, IntoElement, ListState, Pixels, Point,
    ScrollDelta, ScrollEvent, ScrollHandle, Styled, UniformListScrollHandle, Window, canvas, point,
    px,
};

use crate::focus::child_id;

/// Chromium's `kScrollbarPixelsPerCocoaTick`: macOS reports a wheel notch in lines, and Electron moved 40 px for each.
pub(crate) const NOTCH: f32 = 40.;
pub(crate) const GLIDE: Duration = Duration::from_millis(120);

/// Fast from the notch, settling on its target without passing it.
pub(crate) fn ease_out(progress: f32) -> f32 {
    1. - (1. - progress).powi(3)
}

/// Something that scrolls: its offset runs from zero down to minus its end on each axis, as `ScrollHandle`'s does.
pub(crate) trait Scroller {
    fn at(&self) -> Point<Pixels>;
    fn end(&self) -> Point<Pixels>;
    fn put(&self, offset: Point<Pixels>);
}

impl Scroller for ScrollHandle {
    fn at(&self) -> Point<Pixels> {
        self.offset()
    }

    fn end(&self) -> Point<Pixels> {
        self.max_offset()
    }

    fn put(&self, offset: Point<Pixels>) {
        self.set_offset(offset);
    }
}

impl Scroller for UniformListScrollHandle {
    fn at(&self) -> Point<Pixels> {
        self.0.borrow().base_handle.offset()
    }

    fn end(&self) -> Point<Pixels> {
        self.0.borrow().base_handle.max_offset()
    }

    fn put(&self, offset: Point<Pixels>) {
        self.0.borrow().base_handle.set_offset(offset);
    }
}

impl Scroller for ListState {
    fn at(&self) -> Point<Pixels> {
        self.scroll_px_offset_for_scrollbar()
    }

    fn end(&self) -> Point<Pixels> {
        self.max_offset_for_scrollbar()
    }

    fn put(&self, offset: Point<Pixels>) {
        self.scroll_by(self.at().y - offset.y);
    }
}

#[derive(Clone, Copy)]
struct Run {
    from: Point<Pixels>,
    to: Point<Pixels>,
    started: Instant,
}

/// A wheel's notches eased onto their target: each notch extends the running glide, a precise scroll ends it.
#[derive(Default)]
pub(crate) struct Glide(Cell<Option<Run>>);

impl Glide {
    /// Moves the scroller to where the glide stands now, at render; whether a frame more is needed.
    pub(crate) fn advance(&self, scroller: &dyn Scroller, cx: &App) -> bool {
        let Some(run) = self.0.get() else {
            return false;
        };
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(run.started);
        let progress = (elapsed.as_secs_f32() / GLIDE.as_secs_f32()).min(1.);
        let eased = ease_out(progress);

        scroller.put(point(
            run.from.x + (run.to.x - run.from.x) * eased,
            run.from.y + (run.to.y - run.from.y) * eased,
        ));

        if progress >= 1. {
            self.0.set(None);
        }

        progress < 1.
    }

    /// Takes a notch the scroller can follow, and leaves one it cannot to the scroller around it.
    pub(crate) fn wheel(
        &self,
        event: &ScrollEvent,
        axis: Axis,
        scroller: &dyn Scroller,
        window: &mut Window,
        cx: &mut App,
    ) {
        let ScrollDelta::Lines(lines) = event.delta else {
            self.0.set(None);
            return;
        };
        let along = match axis {
            Axis::Vertical if lines.y != 0. => lines.y,
            Axis::Horizontal if lines.x != 0. => lines.x,
            Axis::Vertical => lines.x,
            Axis::Horizontal => lines.y,
        };

        if along == 0. {
            return;
        }

        let current = scroller.at();
        let running = self.0.get();
        let base = running.map_or(current, |run| run.to);
        let end = scroller.end();
        let step = px(along * NOTCH);
        let to = match axis {
            Axis::Vertical => point(current.x, (base.y + step).clamp(-end.y, px(0.))),
            Axis::Horizontal => point((base.x + step).clamp(-end.x, px(0.)), current.y),
        };

        if running.is_none() && to == current {
            return;
        }

        cx.stop_propagation();

        if cx.reduce_motion() {
            self.0.set(None);
            scroller.put(to);
        } else {
            self.0.set(Some(Run {
                from: current,
                to,
                started: cx.background_executor().now(),
            }));
        }

        window.refresh();
    }
}

/// The glide a scroller keeps between frames.
pub(crate) fn glide_of(id: &ElementId, window: &mut Window, cx: &mut App) -> Rc<Glide> {
    window
        .use_keyed_state(child_id(id, "glide"), cx, |_, _| Rc::new(Glide::default()))
        .read(cx)
        .clone()
}

/// Laid over a scroller's viewport, after it: its wheel notches glide, and a glide under way asks for its next frame.
pub(crate) fn wheel_glide<S: Scroller + 'static>(
    id: &ElementId,
    scroller: S,
    axis: Axis,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<S> {
    let glide = glide_of(id, window, cx);
    let moving = glide.advance(&scroller, cx);

    canvas(
        move |bounds, window, _| {
            if moving {
                window.request_animation_frame();
            }
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        },
        move |_, hitbox, window, _| {
            // Capture runs in paint order, so the innermost scroller under the pointer hears the notch first.
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && hitbox.should_handle_scroll(window) {
                    glide.wheel(event, axis, &scroller, window, cx);
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

#[cfg(test)]
mod tests {
    use gpui::{
        Context, Entity, InteractiveElement, ParentElement, Render, StatefulInteractiveElement,
        TestAppContext, VisualTestContext, div,
    };

    use super::*;
    use crate::testing::{FRAME_MILLIS, frame, glide_out, notch, rooted, wheel_pixels};

    /// A bare scroller, without the scrollbar whose fade runs on the wall clock, holding a smaller one at its top.
    struct Pane {
        outer: ScrollHandle,
        inner: ScrollHandle,
        nested: bool,
    }

    impl Render for Pane {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let inner = self.nested.then(|| {
                div()
                    .relative()
                    .h(px(200.))
                    .child(
                        div()
                            .id("inner")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.inner)
                            .child(div().h(px(400.))),
                    )
                    .child(wheel_glide(
                        &"inner".into(),
                        self.inner.clone(),
                        Axis::Vertical,
                        window,
                        cx,
                    ))
            });

            div().size_full().child(
                div()
                    .relative()
                    .w(px(300.))
                    .h(px(300.))
                    .child(
                        div()
                            .id("outer")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.outer)
                            .children(inner)
                            .child(div().h(px(2000.))),
                    )
                    .child(wheel_glide(
                        &"outer".into(),
                        self.outer.clone(),
                        Axis::Vertical,
                        window,
                        cx,
                    )),
            )
        }
    }

    const BELOW: Point<Pixels> = point(px(150.), px(250.));
    const OVER_INNER: Point<Pixels> = point(px(150.), px(100.));

    fn pane(nested: bool, cx: &mut TestAppContext) -> (Entity<Pane>, &mut VisualTestContext) {
        let (pane, cx) = rooted(cx, move |_, _| Pane {
            outer: ScrollHandle::new(),
            inner: ScrollHandle::new(),
            nested,
        });

        frame(0, cx);
        (pane, cx)
    }

    fn outer(pane: &Entity<Pane>, cx: &mut VisualTestContext) -> f32 {
        pane.read_with(cx, |pane, _| f32::from(pane.outer.offset().y))
    }

    fn inner(pane: &Entity<Pane>, cx: &mut VisualTestContext) -> f32 {
        pane.read_with(cx, |pane, _| f32::from(pane.inner.offset().y))
    }

    #[gpui::test]
    fn three_notches_land_where_three_unanimated_notches_would(cx: &mut TestAppContext) {
        let mut plain = cx.clone();
        let (pane_glided, glided) = pane(false, cx);

        for _ in 0..3 {
            notch(BELOW, 1., glided);
        }
        glide_out(glided);

        let (pane_plain, plain) = pane(false, &mut plain);

        plain.update(|_, cx| cx.set_reduce_motion(true));
        for _ in 0..3 {
            notch(BELOW, 1., plain);
        }

        assert_eq!(
            outer(&pane_plain, plain),
            -3. * NOTCH,
            "a still notch moves at once"
        );
        assert_eq!(outer(&pane_glided, glided), outer(&pane_plain, plain));
    }

    #[gpui::test]
    fn a_notch_during_a_glide_extends_it(cx: &mut TestAppContext) {
        let (pane, cx) = pane(false, cx);

        notch(BELOW, 1., cx);
        frame(3 * FRAME_MILLIS, cx);

        let partway = outer(&pane, cx);

        assert!(-NOTCH < partway && partway < 0., "under way: {partway}");

        notch(BELOW, 1., cx);

        let mut last = partway;

        for _ in 0..5 {
            frame(FRAME_MILLIS, cx);

            let now = outer(&pane, cx);

            assert!(now <= last, "the glide never turns back: {last} then {now}");
            last = now;
        }

        assert!(
            -2. * NOTCH < last && last < -NOTCH,
            "past the first notch's target when it would have stopped, still under way: {last}"
        );

        glide_out(cx);

        assert_eq!(outer(&pane, cx), -2. * NOTCH);
    }

    #[gpui::test]
    fn no_frame_is_asked_at_rest(cx: &mut TestAppContext) {
        let (_, cx) = pane(false, cx);

        assert_eq!(frame(FRAME_MILLIS, cx), 0, "before the wheel");

        notch(BELOW, 1., cx);

        assert!(
            frame(FRAME_MILLIS, cx) > 0,
            "a glide under way asks for its frames"
        );

        glide_out(cx);

        assert_eq!(frame(FRAME_MILLIS, cx), 0, "once it lands");
    }

    #[gpui::test]
    fn a_glide_stops_at_the_end_without_passing_it(cx: &mut TestAppContext) {
        let (pane, cx) = pane(false, cx);
        let end = -(2000. - 300.);

        notch(BELOW, 60., cx);

        let mut last = 0.;

        for _ in 0..12 {
            frame(FRAME_MILLIS, cx);

            let now = outer(&pane, cx);

            assert!(now >= end && now <= last, "{now} after {last}, end {end}");
            last = now;
        }

        assert_eq!(last, end);
    }

    #[gpui::test]
    fn a_precise_scroll_moves_at_once_and_ends_the_glide(cx: &mut TestAppContext) {
        let (pane, cx) = pane(false, cx);

        notch(BELOW, 1., cx);
        frame(2 * FRAME_MILLIS, cx);

        let partway = outer(&pane, cx);

        wheel_pixels(BELOW, 30., cx);

        let swiped = outer(&pane, cx);

        assert_eq!(swiped, partway - 30.);

        glide_out(cx);

        assert_eq!(outer(&pane, cx), swiped, "the notch's glide is over");
    }

    #[gpui::test]
    fn the_innermost_scroller_takes_the_notch_until_it_reaches_its_end(cx: &mut TestAppContext) {
        let (pane, cx) = pane(true, cx);

        notch(OVER_INNER, 10., cx);
        glide_out(cx);

        assert_eq!(inner(&pane, cx), -200., "the inner list runs to its end");
        assert_eq!(outer(&pane, cx), 0., "the page around it stays");

        notch(OVER_INNER, 1., cx);
        glide_out(cx);

        assert_eq!(inner(&pane, cx), -200.);
        assert_eq!(
            outer(&pane, cx),
            -NOTCH,
            "a notch the inner list cannot follow moves the page"
        );
    }
}
