use std::time::Duration;

use gpui::{
    Animation, AnimationExt, App, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, svg,
};

use crate::focus::child_id;
use crate::scale::u;
use crate::theme::{ActiveTheme, Theme};
use crate::tokens::MOTION_BREATHE;
use crate::tooltip::with_pointer_tooltip;

/// The shape carries the state on its own; the tone only confirms it, so the dot survives pure greys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusShape {
    Filled,
    Empty,
    Struck,
    Breathing,
    Ringed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Ok,
    Warn,
    Danger,
}

impl Tone {
    pub fn color(self, theme: &Theme) -> Hsla {
        match self {
            Self::Neutral => theme.colors.ink_3,
            Self::Ok => theme.colors.ok,
            Self::Warn => theme.colors.warn,
            Self::Danger => theme.colors.danger,
        }
    }

    /// The pill's frame: the tone at 40 %, or the strong line for a neutral state.
    pub fn frame(self, theme: &Theme) -> Hsla {
        match self {
            Self::Neutral => theme.colors.line_strong,
            tone => tone.color(theme).opacity(0.4),
        }
    }
}

impl StatusShape {
    fn path(self) -> &'static str {
        match self {
            Self::Filled | Self::Breathing => "shapes/filled.svg",
            Self::Empty => "shapes/empty.svg",
            Self::Struck => "shapes/struck.svg",
            Self::Ringed => "shapes/ringed.svg",
        }
    }
}

#[derive(IntoElement)]
pub struct StatusDot {
    shape: StatusShape,
    tone: Tone,
    size: f32,
    id: Option<ElementId>,
    label: Option<SharedString>,
}

impl StatusDot {
    pub fn new(shape: StatusShape, tone: Tone) -> Self {
        Self {
            shape,
            tone,
            size: 10.,
            id: None,
            label: None,
        }
    }

    /// The state in words, for the bubble the dot carries and for assistive readers; needs an `id`.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// A breathing dot animates, and an animation needs an identity of its own.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
}

impl RenderOnce for StatusDot {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let dot = svg()
            .path(self.shape.path())
            .size(u(self.size))
            .flex_none()
            .text_color(self.tone.color(cx.theme()));

        let dot = match (self.shape, &self.id) {
            (StatusShape::Breathing, Some(id)) if !cx.reduce_motion() => dot
                .with_animation(
                    id.clone(),
                    Animation::new(Duration::from_millis(MOTION_BREATHE.millis))
                        .repeat()
                        .with_easing(breathe),
                    |dot, delta| dot.opacity(delta),
                )
                .into_any_element(),
            _ => dot.into_any_element(),
        };

        match (self.id, self.label) {
            (Some(id), Some(label)) => {
                let named = child_id(&id, "named");
                let frame = div()
                    .id(named.clone())
                    .flex()
                    .flex_none()
                    .aria_label(label.clone())
                    .child(dot);

                with_pointer_tooltip(frame, &named, label, window, cx).into_any_element()
            }
            _ => dot,
        }
    }
}

/// The `breathe` keyframes of `packages/design`: full, down to 0.35 at mid-period, full again.
pub(crate) fn breathe(delta: f32) -> f32 {
    let wave = 0.5 - 0.5 * (delta * std::f32::consts::TAU).cos();

    1. - 0.65 * wave
}
