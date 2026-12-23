use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, Bounds, ContentMask, ElementId, Hsla, InteractiveElement, IntoElement, MouseMoveEvent,
    ParentElement, PathBuilder, Pixels, Point, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, fill, point, prelude::FluentBuilder,
    px, relative, size,
};

use crate::focus::child_id;
use crate::label::Label;
use crate::scale::{on, u};
use crate::theme::ActiveTheme;
use crate::typography::TypeExt;

const PLOT_HEIGHT: f32 = 88.;
const SCALE_WIDTH: f32 = 44.;
const TICK_HEIGHT: f32 = 12.;
const STROKE: f32 = 1.5;
const DOT: f32 = 5.;
/// How far the pointer may stand from a reading of its own before nothing is read out.
const REACH: f32 = 12.;
const FILL_OPACITY: f32 = 0.08;

/// One reading, as shares of the plot: 0 at the left or the bottom, 1 at the right or the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChartPoint {
    pub x: f32,
    pub y: f32,
}

/// A mark of the vertical axis and what it reads.
pub struct ChartTick {
    pub at: f32,
    pub label: SharedString,
}

type Readout = Rc<dyn Fn(usize) -> SharedString>;

/// One measure over time, as a line on a real axis. A missing stretch is a new run, never a straight line across it.
#[derive(IntoElement)]
pub struct Chart {
    id: ElementId,
    label: SharedString,
    runs: Vec<Vec<ChartPoint>>,
    ticks: Vec<ChartTick>,
    from: SharedString,
    to: SharedString,
    limit: Option<f32>,
    note: Option<SharedString>,
    empty: SharedString,
    readout: Option<Readout>,
}

impl Chart {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        runs: Vec<Vec<ChartPoint>>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            runs: runs.into_iter().filter(|run| !run.is_empty()).collect(),
            ticks: Vec::new(),
            from: SharedString::default(),
            to: SharedString::default(),
            limit: None,
            note: None,
            empty: SharedString::default(),
            readout: None,
        }
    }

    pub fn ticks(mut self, ticks: Vec<ChartTick>) -> Self {
        self.ticks = ticks;
        self
    }

    /// The period, written at both ends of the horizontal axis.
    pub fn period(mut self, from: impl Into<SharedString>, to: impl Into<SharedString>) -> Self {
        self.from = from.into();
        self.to = to.into();
        self
    }

    /// The share past which the line takes the warning colour.
    pub fn limit(mut self, limit: f32) -> Self {
        self.limit = Some(limit.clamp(0., 1.));
        self
    }

    /// What the heading reads while nothing is pointed at.
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// What an empty plot says.
    pub fn empty(mut self, empty: impl Into<SharedString>) -> Self {
        self.empty = empty.into();
        self
    }

    /// The words of the reading pointed at, by its place among every run's points.
    pub fn readout(mut self, readout: impl Fn(usize) -> SharedString + 'static) -> Self {
        self.readout = Some(Rc::new(readout));
        self
    }
}

#[derive(Default)]
struct Pointer {
    at: Option<f32>,
    plot: Rc<Cell<Bounds<Pixels>>>,
}

/// The reading under `at`: the nearest of the run it crosses, or one within `reach`; in a gap, none.
fn pointed(runs: &[Vec<ChartPoint>], at: f32, reach: f32) -> Option<(usize, ChartPoint)> {
    let mut index = 0;
    let mut nearest: Option<(usize, ChartPoint, f32)> = None;

    for run in runs {
        let crossed = run.first().is_some_and(|first| first.x <= at)
            && run.last().is_some_and(|last| at <= last.x);

        for reading in run {
            let away = (reading.x - at).abs();
            let closer = nearest.is_none_or(|(_, _, held)| away < held);

            if closer && (crossed || away <= reach) {
                nearest = Some((index, *reading, away));
            }

            index += 1;
        }
    }

    nearest.map(|(index, reading, _)| (index, reading))
}

fn placed(reading: ChartPoint, plot: Bounds<Pixels>) -> Point<Pixels> {
    point(
        plot.left() + plot.size.width * reading.x.clamp(0., 1.),
        plot.bottom() - plot.size.height * reading.y.clamp(0., 1.),
    )
}

fn paint_dot(at: Point<Pixels>, color: Hsla, window: &mut Window) {
    let diameter = on(DOT, window);
    let corner = point(at.x - diameter / 2., at.y - diameter / 2.);

    window.paint_quad(
        fill(Bounds::new(corner, size(diameter, diameter)), color).corner_radii(diameter / 2.),
    );
}

fn paint_runs(runs: &[Vec<ChartPoint>], plot: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    for run in runs {
        let (Some(first), Some(last)) = (run.first(), run.last()) else {
            continue;
        };

        if run.len() == 1 {
            paint_dot(placed(*first, plot), color, window);
            continue;
        }

        let mut line = PathBuilder::stroke(on(STROKE, window));
        let mut area = PathBuilder::fill();

        area.move_to(point(placed(*first, plot).x, plot.bottom()));

        for (index, reading) in run.iter().enumerate() {
            let at = placed(*reading, plot);

            if index == 0 {
                line.move_to(at);
            } else {
                line.line_to(at);
            }

            area.line_to(at);
        }

        area.line_to(point(placed(*last, plot).x, plot.bottom()));
        area.close();

        if let Ok(area) = area.build() {
            window.paint_path(area, color.opacity(FILL_OPACITY));
        }

        if let Ok(line) = line.build() {
            window.paint_path(line, color);
        }
    }
}

/// The line in ink, and the part of it past the limit in the warning colour: the same drawing, seen through two masks.
fn paint_split(
    runs: &[Vec<ChartPoint>],
    plot: Bounds<Pixels>,
    limit: Option<f32>,
    colors: (Hsla, Hsla),
    window: &mut Window,
) {
    let (ink, warn) = colors;
    let margin = on(DOT, window);
    let (left, right) = (plot.left() - margin, plot.right() + margin);
    let (top, bottom) = (plot.top() - margin, plot.bottom() + margin);
    let split = limit.map_or(top, |limit| plot.bottom() - plot.size.height * limit);
    let halves = [
        (point(left, split), point(right, bottom), ink),
        (point(left, top), point(right, split), warn),
    ];

    for (from, to, color) in halves {
        let mask = ContentMask {
            bounds: Bounds::from_corners(from, to),
        };

        window.with_content_mask(Some(mask), |window| paint_runs(runs, plot, color, window));
    }
}

impl RenderOnce for Chart {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let pointer =
            window.use_keyed_state(child_id(&self.id, "pointer"), cx, |_, _| Pointer::default());
        let (at, plot) = {
            let pointer = pointer.read(cx);

            (pointer.at, pointer.plot.clone())
        };
        let width = plot.get().size.width;
        let reach = if width > px(0.) {
            on(REACH, window) / width
        } else {
            0.
        };
        let read = at.and_then(|at| pointed(&self.runs, at, reach));
        let said = read
            .and_then(|(index, _)| self.readout.as_ref().map(|readout| readout(index)))
            .map(|words| (words, colors.ink))
            .or_else(|| self.note.clone().map(|note| (note, colors.ink_3)));
        let spoken = match &self.note {
            Some(note) => format!("{}, {note}", self.label).into(),
            None => self.label.clone(),
        };

        let heading = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .min_w_0()
            .child(Label::new(self.label))
            .children(said.map(|(words, color)| {
                div()
                    .min_w_0()
                    .truncate()
                    .font_data()
                    .text_small()
                    .text_color(color)
                    .child(words)
            }));

        let blank = self.runs.is_empty();
        let last = self.runs.last().and_then(|run| run.last()).copied();
        let runs = self.runs;
        let limit = self.limit;
        let marks: Vec<f32> = self
            .ticks
            .iter()
            .map(|tick| tick.at)
            .filter(|at| !blank || *at <= 0. || *at >= 1.)
            .collect();
        let measured = plot.clone();
        let crossed = read.map(|(_, reading)| reading);
        let drawing = canvas(
            move |bounds, _, _| measured.set(bounds),
            move |bounds, _, window, _| {
                for at in marks {
                    let y = placed(ChartPoint { x: 0., y: at }, bounds).y;

                    window.paint_quad(fill(
                        Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(1.))),
                        colors.line,
                    ));
                }

                paint_split(&runs, bounds, limit, (colors.ink_2, colors.warn), window);

                let tone = |reading: ChartPoint| {
                    if limit.is_some_and(|limit| reading.y > limit) {
                        colors.warn
                    } else {
                        colors.ink
                    }
                };

                if let Some(reading) = crossed {
                    let at = placed(reading, bounds);

                    window.paint_quad(fill(
                        Bounds::new(point(at.x, bounds.top()), size(px(1.), bounds.size.height)),
                        colors.line_strong,
                    ));
                    paint_dot(at, tone(reading), window);
                } else if let Some(reading) = last {
                    paint_dot(placed(reading, bounds), tone(reading), window);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let (moving, leaving) = (pointer.clone(), pointer);
        let area = div()
            .id(child_id(&self.id, "plot"))
            .debug_selector(|| "chart-plot".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h(u(PLOT_HEIGHT))
            .on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
                let bounds = plot.get();

                if bounds.size.width <= px(0.) {
                    return;
                }

                let at = (event.position.x - bounds.left()) / bounds.size.width;

                moving.update(cx, |pointer, cx| {
                    if pointer.at != Some(at) {
                        pointer.at = Some(at);
                        cx.notify();
                    }
                });
            })
            .on_hover(move |hovered, _, cx| {
                if !*hovered {
                    leaving.update(cx, |pointer, cx| {
                        pointer.at = None;
                        cx.notify();
                    });
                }
            })
            .child(drawing)
            .when(blank, |area| {
                area.child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(self.empty),
                )
            });

        let scale = div()
            .relative()
            .flex_none()
            .w(u(SCALE_WIDTH))
            .h(u(PLOT_HEIGHT))
            .children(self.ticks.into_iter().map(|tick| {
                div()
                    .absolute()
                    .right_0()
                    .top(relative(1. - tick.at))
                    .mt(u(-TICK_HEIGHT / 2.))
                    .h(u(TICK_HEIGHT))
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .child(tick.label)
            }));

        let period = div()
            .pl(u(SCALE_WIDTH + 8.))
            .flex()
            .justify_between()
            .child(self.from)
            .child(self.to);

        div()
            .id(self.id)
            .role(Role::Image)
            .aria_label(spoken)
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(u(14.))
            .child(heading)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(6.))
                    .font_data()
                    .text_caption()
                    .text_color(colors.ink_3)
                    .child(div().flex().gap(u(8.)).child(scale).child(area))
                    .child(period),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Context, Modifiers, Render, TestAppContext};

    use super::*;
    use crate::testing::{at_width, drawn, rooted};

    fn at(x: f32) -> ChartPoint {
        ChartPoint { x, y: 0.5 }
    }

    #[test]
    fn the_pointer_reads_the_nearest_reading_and_nothing_in_a_gap() {
        let runs = [vec![at(0.1), at(0.2)], vec![at(0.6)], vec![at(0.8), at(1.)]];
        let index = |x: f32| pointed(&runs, x, 0.02).map(|(index, _)| index);

        assert_eq!(index(0.14), Some(0));
        assert_eq!(index(0.17), Some(1));
        assert_eq!(index(0.4), None, "between two runs nothing was read");
        assert_eq!(index(0.61), Some(2), "a lone reading is reached beside it");
        assert_eq!(index(0.85), Some(3));
        assert_eq!(index(0.95), Some(4));
        assert_eq!(pointed(&[], 0.5, 1.), None);
    }

    struct Host(Rc<Cell<Option<usize>>>);

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let read = self.0.clone();

            div().size_full().child(
                Chart::new("probe", "Memory", vec![vec![at(0.), at(0.5), at(1.)]]).readout(
                    move |index| {
                        read.set(Some(index));
                        "read".into()
                    },
                ),
            )
        }
    }

    #[gpui::test]
    fn hovering_the_plot_reads_the_value_under_the_pointer(cx: &mut TestAppContext) {
        let read: Rc<Cell<Option<usize>>> = Rc::default();
        let held = read.clone();
        let (_, cx) = rooted(cx, move |_, _| Host(held));

        at_width(940., cx);
        assert_eq!(read.get(), None, "nothing is read out before a hover");

        let plot = drawn("chart-plot", cx);

        cx.simulate_mouse_move(plot.center(), None, Modifiers::none());
        cx.run_until_parked();

        assert_eq!(read.get(), Some(1));
    }
}
