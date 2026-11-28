use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, App, ElementId, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, div, prelude::FluentBuilder, relative,
};

use crate::focus::child_id;
use crate::scale::u;
use crate::status_dot::{Tone, breathe};
use crate::theme::ActiveTheme;
use crate::tokens::MOTION_BREATHE;

/// How far work has gone, or, without a count, that it goes on. While the work runs the fill breathes,
/// as the breathing dot does; it is ink while it runs and takes the tone once it ended badly.
#[derive(IntoElement)]
pub struct Progress {
    id: ElementId,
    label: SharedString,
    value: Option<f32>,
    running: bool,
    tone: Option<Tone>,
}

impl Progress {
    /// `value` from 0 to 100, or `None` for work whose length is not known, which always breathes.
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: Option<f32>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value,
            running: false,
            tone: None,
        }
    }

    /// The work behind a counted bar is still going.
    pub fn running(mut self, running: bool) -> Self {
        self.running = running;
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = Some(tone);
        self
    }
}

impl RenderOnce for Progress {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let fill = self.tone.map_or(theme.colors.ink, |tone| tone.color(theme));
        let breathes = (self.running || self.value.is_none()) && !cx.reduce_motion();
        let share = self.value.map_or(1., |value| value.clamp(0., 100.) / 100.);

        let bar = div().h_full().rounded_full().bg(fill).w(relative(share));
        let bar: AnyElement = if breathes {
            bar.with_animation(
                child_id(&self.id, "breathe"),
                Animation::new(Duration::from_millis(MOTION_BREATHE.millis))
                    .repeat()
                    .with_easing(breathe),
                |bar, delta| bar.opacity(delta),
            )
            .into_any_element()
        } else {
            bar.into_any_element()
        };

        gpui_base::Progress::new(self.id)
            .accessibility_label(self.label)
            .indeterminate(self.value.is_none())
            .when_some(self.value, gpui_base::Progress::value)
            .w_full()
            .h(u(4.))
            .overflow_hidden()
            .rounded_full()
            .bg(theme.colors.line)
            .child(bar)
    }
}
