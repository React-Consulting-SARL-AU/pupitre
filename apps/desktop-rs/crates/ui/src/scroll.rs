use std::time::Duration;

use gpui::{
    AnyElement, App, Axis, ElementId, InteractiveElement, IntoElement, ParentElement, Refineable,
    RenderOnce, ScrollHandle, StatefulInteractiveElement, StyleRefinement, Styled, Window, div, px,
};
use gpui_base::{
    Scrollbar, ScrollbarHandle, ScrollbarMode, ScrollbarMotion, ScrollbarStyles, ScrollbarTheme,
};

use crate::focus::child_id;
use crate::glide::wheel_glide;
use crate::reorder::scroll_while_dragging;
use crate::theme::Theme;
use crate::tokens::{MOTION_EXIT, MOTION_FAST};

/// A thin `line-strong` thumb that arrives with the scroll and leaves once the page rests, widening under the pointer.
/// gpui-base takes the bar's sizes in pixels, so they are set at the zoom in force and set again when it changes.
pub(crate) fn install_scrollbar(theme: &Theme, scale: f32, cx: &mut App) {
    let rest = theme.colors.line_strong;
    let held = theme.colors.ink_4;
    let at = |design: f32| px(design * scale);
    let styles = ScrollbarStyles::default()
        .track(|track| track.bg(gpui::transparent_black()).width(at(12.)))
        .thumb(|thumb| {
            thumb
                .bg(rest)
                .width(at(4.))
                .inset(at(4.))
                .radius(at(2.))
                .min_length(at(32.))
        })
        .thumb_hover(|thumb| thumb.bg(held).width(at(6.)).inset(at(3.)).radius(at(3.)))
        .thumb_active(|thumb| thumb.bg(held).width(at(6.)).inset(at(3.)).radius(at(3.)));
    let motion = ScrollbarMotion::default()
        .with_idle(Duration::from_millis(900))
        .with_enter(Duration::from_millis(MOTION_FAST.millis))
        .with_exit(Duration::from_millis(MOTION_EXIT.millis))
        .with_expand(Duration::from_millis(MOTION_FAST.millis));

    let base = gpui_base::Theme::global_mut(cx);

    base.scrollbar = ScrollbarTheme::new()
        .with_mode(ScrollbarMode::Scrolling)
        .with_motion(motion)
        .with_styles(styles);
    base.resizable.handle = Some(theme.colors.line);
    base.resizable.active_handle = Some(theme.colors.line_strong);
}

/// Laid over the right edge of the nearest relative parent.
pub fn scrollbar<H: ScrollbarHandle + Clone>(id: impl Into<ElementId>, handle: &H) -> Scrollbar {
    Scrollbar::vertical(handle).id(id)
}

/// A region that scrolls vertically under its own scrollbar; the content never jumps when the bar shows.
#[derive(IntoElement)]
pub struct ScrollArea {
    id: ElementId,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl ScrollArea {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Styled for ScrollArea {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for ScrollArea {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = window
            .use_keyed_state(child_id(&self.id, "scroll"), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();

        let content = div()
            .id(self.id.clone())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&handle)
            .children(self.children);
        let mut content = scroll_while_dragging(content, &handle, Axis::Vertical);

        content.style().refine(&self.style);

        div()
            .relative()
            .size_full()
            .min_h_0()
            .child(content)
            .child(wheel_glide(
                &self.id,
                handle.clone(),
                Axis::Vertical,
                window,
                cx,
            ))
            .child(scrollbar(child_id(&self.id, "bar"), &handle))
    }
}
