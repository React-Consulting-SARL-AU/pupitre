use gpui::{App, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div, px};

use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_XS;
use crate::typography::TypeExt;

/// A key as the keyboard shows it, for a shortcut written beside its gesture.
#[derive(IntoElement)]
pub struct Kbd {
    key: SharedString,
}

impl Kbd {
    pub fn new(key: impl Into<SharedString>) -> Self {
        Self { key: key.into() }
    }
}

impl RenderOnce for Kbd {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();

        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(20.))
            .min_w(px(20.))
            .px(px(6.))
            .rounded(px(RADIUS_XS))
            .border_1()
            .border_color(theme.colors.line_strong)
            .bg(theme.colors.raised)
            .shadow(theme.raised.clone())
            .whitespace_nowrap()
            .font_ui()
            .text_small()
            .line_height(px(14.))
            .text_color(theme.colors.ink_2)
            .child(self.key)
    }
}
