use gpui::{App, BoxShadow, Global, Hsla, Window, WindowAppearance, point, px};

use crate::scroll::install_scrollbar;
use crate::tokens::{
    DARK_HEX, DARK_SHADOW_OVERLAY, DARK_SHADOW_RAISED, LIGHT_HEX, LIGHT_SHADOW_OVERLAY,
    LIGHT_SHADOW_RAISED, Palette, ShadowLayer,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

impl From<WindowAppearance> for Appearance {
    fn from(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::Light,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub appearance: Appearance,
    pub colors: Palette,
    pub raised: Vec<BoxShadow>,
    pub overlay: Vec<BoxShadow>,
}

impl Global for Theme {}

/// Shadows are drawn in pixels, not rems: their offset and blur are set at the zoom in force.
fn shadow(layers: &[ShadowLayer], scale: f32) -> Vec<BoxShadow> {
    layers
        .iter()
        .map(|layer| BoxShadow {
            color: Hsla::black().opacity(layer.alpha),
            offset: point(px(0.), px(layer.y * scale)),
            blur_radius: px(layer.blur * scale),
            spread_radius: px(0.),
            inset: false,
        })
        .collect()
}

impl Theme {
    pub fn new(appearance: Appearance) -> Self {
        Self::at(appearance, 1.)
    }

    fn at(appearance: Appearance, scale: f32) -> Self {
        match appearance {
            Appearance::Light => Self {
                appearance,
                colors: LIGHT_HEX.into(),
                raised: shadow(&LIGHT_SHADOW_RAISED, scale),
                overlay: shadow(&LIGHT_SHADOW_OVERLAY, scale),
            },
            Appearance::Dark => Self {
                appearance,
                colors: DARK_HEX.into(),
                raised: shadow(&DARK_SHADOW_RAISED, scale),
                overlay: shadow(&DARK_SHADOW_OVERLAY, scale),
            },
        }
    }

    /// Draws the theme's pixel-set parts again at a new zoom: shadows and the scrollbar.
    pub(crate) fn rescale(cx: &mut App) {
        let appearance = cx
            .try_global::<Self>()
            .map_or(Appearance::Light, |theme| theme.appearance);

        Self::install(appearance, cx);
    }

    fn install(appearance: Appearance, cx: &mut App) {
        let scale = crate::scale::get(cx);
        let theme = Self::at(appearance, scale);

        install_scrollbar(&theme, scale, cx);
        cx.set_global(theme);
        cx.refresh_windows();
    }

    /// Follows the system's light or dark setting for as long as the window lives.
    pub fn follow_system(window: &mut Window, cx: &mut App) {
        Self::apply(window.appearance().into(), cx);

        window
            .observe_window_appearance(|window, cx| {
                Self::apply(window.appearance().into(), cx);
            })
            .detach();
    }

    pub fn apply(appearance: Appearance, cx: &mut App) {
        if cx.try_global::<Self>().map(|theme| theme.appearance) == Some(appearance) {
            return;
        }

        Self::install(appearance, cx);
    }
}

pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> &Theme {
        self.global::<Theme>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_themes_come_from_the_design_tokens() {
        let light = Theme::new(Appearance::Light);
        let dark = Theme::new(Appearance::Dark);

        assert_eq!(light.colors.base, gpui::rgb(LIGHT_HEX.base).into());
        assert_eq!(dark.colors.ink, gpui::rgb(DARK_HEX.ink).into());
        assert_ne!(light.colors.surface, dark.colors.surface);
        assert_eq!(light.raised.len(), 2);
    }
}
