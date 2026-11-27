use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, canvas, div, px,
};

use crate::focus::child_id;
use crate::tooltip::PointerBubble;

/// A line of text that ends in an ellipsis when its room runs out, and then carries its whole
/// wording in a bubble; it never pushes its neighbours or runs over them.
#[derive(IntoElement)]
pub struct Clipped {
    id: ElementId,
    text: SharedString,
}

impl Clipped {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
        }
    }
}

/// Whether `text` needs more room than `width` in the text style the window is laying out.
fn overflows(text: &SharedString, width: gpui::Pixels, window: &Window) -> bool {
    let style = window.text_style();
    let size = style.font_size.to_pixels(window.rem_size());
    let line =
        window
            .text_system()
            .shape_line(text.clone(), size, &[style.to_run(text.len())], None);

    line.width > width + px(0.5)
}

impl RenderOnce for Clipped {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let cut: Rc<Cell<bool>> = window
            .use_keyed_state(child_id(&self.id, "cut"), cx, |_, _| {
                Rc::new(Cell::new(false))
            })
            .read(cx)
            .clone();
        let was_cut = cut.get();
        let probe = (cut, self.text.clone());

        let line = div()
            .id(self.id.clone())
            .relative()
            .min_w_0()
            .truncate()
            .child(self.text.clone())
            .child(
                canvas(
                    move |bounds, window, _| {
                        let (cut, text) = &probe;
                        let now = overflows(text, bounds.size.width, window);

                        if cut.replace(now) != now {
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

        if was_cut {
            PointerBubble::new(&self.id, self.text, window, cx).on(line)
        } else {
            line
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{Context, Modifiers, Render, TestAppContext, point};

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
                        .w(px(self.width))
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
}
