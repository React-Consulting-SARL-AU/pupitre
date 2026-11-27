use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, img, px, svg,
};

use crate::assets::{logo, logo_path};
use crate::icon::IconName;
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_SM;

/// The plate around a logo of `size`: half as large again, so every logo sits in the same square.
pub fn plate_of(size: f32) -> f32 {
    (size * 1.5).round()
}

/// A module's logo alone, in its colours or in `ink` when the design draws it monochrome; none when the module has no logo.
pub(crate) fn logo_mark(module: &str, size: f32, ink: gpui::Hsla) -> Option<gpui::AnyElement> {
    logo(module).map(|(_, mono)| {
        if mono {
            svg()
                .path(logo_path(module))
                .size(px(size))
                .flex_none()
                .text_color(ink)
                .into_any_element()
        } else {
            img(logo_path(module))
                .size(px(size))
                .flex_none()
                .into_any_element()
        }
    })
}

/// A catalogue module's logo on its plate, in its colours or in ink; a box when the module has none.
#[derive(IntoElement)]
pub struct ServiceLogo {
    module: Option<SharedString>,
    name: SharedString,
    size: f32,
    fallback: IconName,
}

impl ServiceLogo {
    /// `size` is one of 16, 20, 24 or 32, the sizes the screens use.
    pub fn new(module: Option<&str>, name: impl Into<SharedString>, size: f32) -> Self {
        Self {
            module: module.map(|module| SharedString::from(module.to_owned())),
            name: name.into(),
            size,
            fallback: IconName::Box,
        }
    }

    pub fn fallback(mut self, fallback: IconName) -> Self {
        self.fallback = fallback;
        self
    }
}

impl RenderOnce for ServiceLogo {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let plate = px(plate_of(self.size));
        let size = px(self.size);
        let mark = self
            .module
            .as_deref()
            .and_then(|module| logo_mark(module, self.size, colors.ink))
            .unwrap_or_else(|| {
                svg()
                    .path(self.fallback.path())
                    .size(size * 0.7)
                    .text_color(colors.ink_3)
                    .into_any_element()
            });

        div()
            .id(SharedString::from(format!("logo-{}", self.name)))
            .aria_label(self.name)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(plate)
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(colors.line)
            .bg(colors.surface)
            .child(mark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plate_is_half_as_large_again() {
        assert_eq!(plate_of(16.), 24.);
        assert_eq!(plate_of(20.), 30.);
        assert_eq!(plate_of(24.), 36.);
        assert_eq!(plate_of(32.), 48.);
    }
}
