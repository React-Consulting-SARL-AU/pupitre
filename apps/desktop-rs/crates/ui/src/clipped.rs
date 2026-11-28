use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, canvas, div, prelude::FluentBuilder, px,
};

use crate::focus::child_id;
use crate::scale::{on, u};
use crate::tooltip::PointerBubble;

/// A line of text that ends in an ellipsis when its room runs out, and then carries its whole
/// wording in a bubble; it never pushes its neighbours or runs over them.
#[derive(IntoElement)]
pub struct Clipped {
    id: ElementId,
    text: SharedString,
    sizes: Option<(f32, f32)>,
}

impl Clipped {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            sizes: None,
        }
    }

    /// A figure that stays on one line: at `large` while it fits, at `small` when the room is short,
    /// cut with its bubble only past that, as a stat tile's "6,0 Go / 16 Go".
    pub fn fit(mut self, large: f32, small: f32) -> Self {
        self.sizes = Some((large, small));
        self
    }
}

/// How a line meets its room: whole at its size, whole at the smaller size, or cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fit {
    Whole,
    Smaller,
    Cut,
}

/// Whether `text` needs more room than `width` at `size`, in the text style the window is laying out.
fn overflows_at(
    text: &SharedString,
    size: Option<gpui::Pixels>,
    width: gpui::Pixels,
    window: &Window,
) -> bool {
    let style = window.text_style();
    let size = size.unwrap_or_else(|| style.font_size.to_pixels(window.rem_size()));
    let line =
        window
            .text_system()
            .shape_line(text.clone(), size, &[style.to_run(text.len())], None);

    line.width > width + px(0.5)
}

fn fit(
    text: &SharedString,
    sizes: Option<(f32, f32)>,
    width: gpui::Pixels,
    window: &Window,
) -> Fit {
    match sizes {
        None if overflows_at(text, None, width, window) => Fit::Cut,
        None => Fit::Whole,
        Some((large, _)) if !overflows_at(text, Some(on(large, window)), width, window) => {
            Fit::Whole
        }
        Some((_, small)) if !overflows_at(text, Some(on(small, window)), width, window) => {
            Fit::Smaller
        }
        Some(_) => Fit::Cut,
    }
}

impl RenderOnce for Clipped {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let held: Rc<Cell<Fit>> = window
            .use_keyed_state(child_id(&self.id, "cut"), cx, |_, _| {
                Rc::new(Cell::new(Fit::Whole))
            })
            .read(cx)
            .clone();
        let was = held.get();
        let sizes = self.sizes;
        let probe = (held, self.text.clone());

        let line = div()
            .id(self.id.clone())
            .relative()
            .min_w_0()
            .truncate()
            .when_some(sizes, |line, (large, small)| {
                line.text_size(u(if was == Fit::Whole { large } else { small }))
            })
            .child(self.text.clone())
            .child(
                canvas(
                    move |bounds, window, _| {
                        let (held, text) = &probe;
                        let now = fit(text, sizes, bounds.size.width, window);

                        if held.replace(now) != now {
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );

        if was == Fit::Cut {
            PointerBubble::new(&self.id, self.text, window, cx).on(line)
        } else {
            line
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{Context, Modifiers, Render, TestAppContext, point, px};

    use super::*;
    use crate::testing::rooted;
    use crate::tooltip::{BUBBLE, tooltip_layer};

    struct Host {
        width: f32,
    }

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(
                    div()
                        .w(u(self.width))
                        .child(Clipped::new("name", "a-rather-long-project-name-that-runs")),
                )
                .child(tooltip_layer(window, cx))
        }
    }

    fn hovered(width: f32, cx: &mut TestAppContext) -> bool {
        let (_, cx) = rooted(cx, move |_, _| Host { width });

        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.simulate_mouse_move(point(px(10.), px(8.)), None, Modifiers::none());
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();

        cx.debug_bounds(BUBBLE).is_some()
    }

    #[gpui::test]
    fn a_cut_line_carries_its_whole_wording(cx: &mut TestAppContext) {
        assert!(hovered(60., cx));
    }

    #[gpui::test]
    fn a_line_that_fits_needs_no_bubble(cx: &mut TestAppContext) {
        assert!(!hovered(900., cx));
    }

    struct Tile {
        width: f32,
    }

    impl Render for Tile {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(u(self.width)).child(
                div()
                    .debug_selector(|| "figure".into())
                    .child(Clipped::new("memory", "6,0 Go / 16 Go").fit(20., 15.)),
            )
        }
    }

    fn figure_height(width: f32, cx: &mut TestAppContext) -> gpui::Pixels {
        let (_, cx) = rooted(cx, move |_, _| Tile { width });

        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.debug_bounds("figure").unwrap_or_default().size.height
    }

    #[gpui::test]
    fn a_figure_shrinks_before_it_wraps_or_cuts(cx: &mut TestAppContext) {
        let roomy = figure_height(400., &mut cx.clone());
        let short = figure_height(120., cx);

        assert!(
            short < roomy,
            "in short room the figure is set smaller: {short:?} < {roomy:?}"
        );
        assert!(short < px(26.), "and stays on one line");
    }
}
