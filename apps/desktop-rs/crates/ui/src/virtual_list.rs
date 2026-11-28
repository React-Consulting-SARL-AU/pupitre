use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Axis, ElementId, IntoElement, ParentElement, RenderOnce, Styled,
    UniformListScrollHandle, Window, div, uniform_list,
};

use crate::focus::child_id;
use crate::glide::wheel_glide;
use crate::scroll::scrollbar;

type Rows = Rc<dyn Fn(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement>>;

/// Rows of one height, only those on screen built; for a list that grows past what a page can hold.
#[derive(IntoElement)]
pub struct VirtualList {
    id: ElementId,
    count: usize,
    rows: Rows,
    scroll: Option<UniformListScrollHandle>,
}

impl VirtualList {
    pub fn new(
        id: impl Into<ElementId>,
        count: usize,
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            count,
            rows: Rc::new(rows),
            scroll: None,
        }
    }

    /// For a list whose owner scrolls it, as a keyboard walking its rows does.
    pub fn scroll(mut self, handle: &UniformListScrollHandle) -> Self {
        self.scroll = Some(handle.clone());
        self
    }
}

impl RenderOnce for VirtualList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = match self.scroll {
            Some(handle) => handle,
            None => window
                .use_keyed_state(child_id(&self.id, "scroll"), cx, |_, _| {
                    UniformListScrollHandle::new()
                })
                .read(cx)
                .clone(),
        };
        let rows = self.rows.clone();

        div()
            .relative()
            .size_full()
            .child(
                uniform_list(self.id.clone(), self.count, move |range, window, cx| {
                    // Each row is laid out alone, sized to its content: a column stretches it to the list's width.
                    rows(range, window, cx)
                        .into_iter()
                        .map(|row| {
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .child(row)
                                .into_any_element()
                        })
                        .collect()
                })
                .track_scroll(&handle)
                .size_full(),
            )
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
