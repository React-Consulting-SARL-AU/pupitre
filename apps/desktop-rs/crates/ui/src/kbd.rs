use gpui::{App, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div};

use crate::scale::u;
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
            .h(u(20.))
            .min_w(u(20.))
            .px(u(6.))
            .rounded(u(RADIUS_XS))
            .border_1()
            .border_color(theme.colors.line_strong)
            .bg(theme.colors.raised)
            .shadow(theme.raised.clone())
            .whitespace_nowrap()
            .font_ui()
            .text_small()
            .line_height(u(14.))
            .text_color(theme.colors.ink_2)
            .child(self.key)
    }
}
