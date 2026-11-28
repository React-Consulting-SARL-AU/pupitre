use gpui::{App, IntoElement, ParentElement, RenderOnce, Styled, Window, div, svg};

use crate::scale::u;
use crate::theme::ActiveTheme;

/// The `>_` square: black on white in light, white on black in dark, as `packages/design` draws it.
#[derive(IntoElement)]
pub struct Logo {
    size: f32,
}

impl Logo {
    pub fn new(size: f32) -> Self {
        Self { size }
    }
}

impl RenderOnce for Logo {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let size = u(self.size);

        div()
            .relative()
            .size(size)
            .flex_none()
            .child(
                svg()
                    .absolute()
                    .size(size)
                    .path("brand/square.svg")
                    .text_color(colors.inverse),
            )
            .child(
                svg()
                    .absolute()
                    .size(size)
                    .path("brand/glyph.svg")
                    .text_color(colors.inverse_ink),
            )
    }
}
