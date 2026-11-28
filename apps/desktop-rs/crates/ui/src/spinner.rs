use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, App, ElementId, Hsla, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, Role, SharedString, StatefulInteractiveElement, Styled,
    Transformation, Window, div, percentage, svg,
};

use crate::focus::child_id;
use crate::scale::u;
use crate::status_dot::{StatusDot, StatusShape, Tone};
use crate::theme::ActiveTheme;
use crate::tokens::MOTION_SPINNER;
use crate::typography::TypeExt;

/// A control at work; under reduced motion it holds still, the glyph change alone says it.
#[derive(IntoElement)]
pub struct Spinner {
    id: ElementId,
    size: f32,
    color: Hsla,
}

impl Spinner {
    pub fn new(id: impl Into<ElementId>, color: Hsla) -> Self {
        Self {
            id: id.into(),
            size: 13.,
            color,
        }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for Spinner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let glyph = svg()
            .path("shapes/spinner.svg")
            .size(u(self.size))
            .flex_none()
            .text_color(self.color);

        if cx.reduce_motion() {
            return glyph.into_any_element();
        }

        glyph
            .with_animation(
                self.id,
                Animation::new(Duration::from_millis(MOTION_SPINNER.millis)).repeat(),
                |glyph, delta| glyph.with_transformation(Transformation::rotate(percentage(delta))),
            )
            .into_any_element()
    }
}

/// Every wait says what is happening: never a spinner alone.
#[derive(IntoElement)]
pub struct WaitingLine {
    id: ElementId,
    text: SharedString,
    trailing: Option<AnyElement>,
}

impl WaitingLine {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            trailing: None,
        }
    }

    /// After the words, such as a `LiveDuration` counting the wait.
    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }
}

impl RenderOnce for WaitingLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .id(self.id.clone())
            .role(Role::Status)
            .aria_label(self.text.clone())
            .flex()
            .items_center()
            .gap_2()
            .text_color(cx.theme().colors.ink_3)
            .text_small()
            .child(
                StatusDot::new(StatusShape::Breathing, Tone::Neutral)
                    .size(11.)
                    .id(child_id(&self.id, "dot")),
            )
            .child(self.text)
            .children(self.trailing)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Context, InteractiveElement, Render, TestAppContext, px};

    use super::*;
    use crate::testing::rooted;

    const COUNTER: &str = "waiting-counter";

    struct Host;

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().child(
                WaitingLine::new("reading", "Reading the folders")
                    .trailing(div().debug_selector(|| COUNTER.into()).child("4 s")),
            )
        }
    }

    #[gpui::test]
    fn the_trailing_counter_follows_the_words(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| Host);
        let counter = cx.debug_bounds(COUNTER).expect("the counter is drawn");

        assert!(counter.left() > px(100.), "after the words, not over them");
    }
}
