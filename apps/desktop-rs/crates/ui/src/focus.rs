use std::sync::Arc;

use gpui::{BoxShadow, ElementId, Hsla, point, px};

use crate::theme::Theme;

pub(crate) fn child_id(parent: &ElementId, name: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new(parent.clone()), name.into())
}

/// A state a control is drawn in without the pointer or the keyboard putting it there: the gallery's and the tests'.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    Live,
    Hover,
    Pressed,
    Focused,
}

/// Two pixels of `ink` drawn inside the edge: GPUI fills an outer shadow under a transparent control.
pub(crate) fn ring(theme: &Theme) -> Vec<BoxShadow> {
    vec![inner(theme.colors.ink, 2.)]
}

fn inner(color: Hsla, by: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(by),
        inset: true,
    }
}
