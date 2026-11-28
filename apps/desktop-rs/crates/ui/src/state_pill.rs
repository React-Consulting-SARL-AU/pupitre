use gpui::{
    App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
};

use crate::scale::u;
use crate::status_dot::{StatusDot, StatusShape, Tone};
use crate::theme::ActiveTheme;
use crate::typography::TypeExt;

/// A state written out: its dot, its word, a frame in the tone at 40 %.
#[derive(IntoElement)]
pub struct StatePill {
    id: ElementId,
    shape: StatusShape,
    tone: Tone,
    text: SharedString,
}

impl StatePill {
    pub fn new(
        id: impl Into<ElementId>,
        shape: StatusShape,
        tone: Tone,
        text: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            tone,
            text: text.into(),
        }
    }
}

impl RenderOnce for StatePill {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(6.))
            .rounded_full()
            .border_1()
            .border_color(self.tone.frame(theme))
            .px_2()
            .py(u(2.))
            .font_data()
            .text_caption()
            .text_color(theme.colors.ink_2)
            .child(StatusDot::new(self.shape, self.tone).size(9.).id(self.id))
            .child(self.text)
    }
}
