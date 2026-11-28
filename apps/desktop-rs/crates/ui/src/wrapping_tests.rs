use gpui::{
    AnyElement, Bounds, Context, ElementId, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, Styled, TestAppContext, Window, div, px, size,
};

use crate::details::Details;
use crate::menu::{ContextMenu, MenuItem};
use crate::popover::Popover;
use crate::testing::rooted;
use crate::tooltip::{with_tooltip, with_tooltip_focus};

const FRAME: (f32, f32) = (300., 200.);
const FILLER: &str = "filler";

type Wrap = fn(AnyElement, &FocusHandle, &mut Window, &mut Context<Host>) -> AnyElement;

struct Host {
    wrap: Wrap,
    focus: FocusHandle,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filler = div()
            .debug_selector(|| FILLER.into())
            .size_full()
            .into_any_element();

        div()
            .flex()
            .w(px(FRAME.0))
            .h(px(FRAME.1))
            .child((self.wrap)(filler, &self.focus, window, cx))
    }
}

/// A child that asks for the whole of its parent, wrapped: it keeps the frame's size.
fn filler_keeps_the_frame(wrap: Wrap, cx: &mut TestAppContext) -> Bounds<Pixels> {
    let (_, cx) = rooted(cx, move |_, cx| Host {
        wrap,
        focus: cx.focus_handle(),
    });

    cx.debug_bounds(FILLER).expect("the wrapped child is drawn")
}

fn whole(bounds: Bounds<Pixels>) {
    assert_eq!(bounds.size, size(px(FRAME.0), px(FRAME.1)));
}

#[gpui::test]
fn a_context_menu_told_to_fill_keeps_a_filling_target_whole(cx: &mut TestAppContext) {
    whole(filler_keeps_the_frame(
        |filler, _, _, _| {
            ContextMenu::new("menu", filler)
                .fill()
                .item(MenuItem::new("copy", "Copy"))
                .into_any_element()
        },
        cx,
    ));
}

#[gpui::test]
fn a_popover_told_to_fill_keeps_a_filling_trigger_whole(cx: &mut TestAppContext) {
    whole(filler_keeps_the_frame(
        |filler, _, _, _| Popover::new("popover", filler).fill().into_any_element(),
        cx,
    ));
}

#[gpui::test]
fn a_tooltip_trigger_keeps_its_filling_child_whole(cx: &mut TestAppContext) {
    whole(filler_keeps_the_frame(
        |filler, _, window, cx| {
            let id = ElementId::from("tip");
            let trigger = div().id(id.clone()).size_full().child(filler);

            with_tooltip(trigger, &id, "Terminal".into(), window, cx).into_any_element()
        },
        cx,
    ));
}

#[gpui::test]
fn a_focus_tooltip_trigger_keeps_its_filling_child_whole(cx: &mut TestAppContext) {
    whole(filler_keeps_the_frame(
        |filler, focus, window, cx| {
            let id = ElementId::from("tip-focus");
            let trigger = div().id(id.clone()).size_full().child(filler);

            with_tooltip_focus(trigger, &id, "Terminal".into(), focus, window, cx)
                .into_any_element()
        },
        cx,
    ));
}

#[gpui::test]
fn an_open_details_gives_its_body_the_whole_width(cx: &mut TestAppContext) {
    let filled = filler_keeps_the_frame(
        |filler, _, _, _| {
            div()
                .w_full()
                .child(
                    Details::new("details", "Advanced")
                        .open(true)
                        .child(div().h(px(40.)).child(filler)),
                )
                .into_any_element()
        },
        cx,
    );

    assert_eq!(filled.size.width, px(FRAME.0));
}
