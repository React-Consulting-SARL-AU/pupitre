use gpui::{App, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div};

use crate::theme::ActiveTheme;
use crate::typography::TypeExt;

/// The group caption in spaced capitals; GPUI has no letter spacing, so the capitals alone carry it.
#[derive(IntoElement)]
pub struct Label {
    text: SharedString,
}

impl Label {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into() }
    }
}

impl RenderOnce for Label {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .flex_none()
            .text_label()
            .text_color(cx.theme().colors.ink_3)
            .child(self.text.to_uppercase())
    }
}
