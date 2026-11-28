use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, Styled, Window, div,
    prelude::FluentBuilder,
};

use crate::scale::u;
use crate::status_dot::Tone;
use crate::theme::ActiveTheme;
use crate::typography::TypeExt;

/// Electron's `STEP_COLUMN`: the centred reading column of a step-by-step screen.
pub const STEP_COLUMN: f32 = 768.;

/// The bar a form ends on: what the gestures will do on the left, the gestures on the right.
#[derive(IntoElement)]
pub struct ActionBar {
    note: Option<AnyElement>,
    tone: Tone,
    column: bool,
    actions: Vec<AnyElement>,
}

impl ActionBar {
    pub fn new() -> Self {
        Self {
            note: None,
            tone: Tone::Neutral,
            column: true,
            actions: Vec::new(),
        }
    }

    /// Words, or words with a link in them.
    pub fn note(mut self, note: impl IntoElement) -> Self {
        self.note = Some(note.into_any_element());
        self
    }

    /// `Danger` when the note says why the gestures are refused; any other tone reads neutral.
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// Off for a page whose content spans the whole width instead of the step column.
    pub fn column(mut self, column: bool) -> Self {
        self.column = column;
        self
    }
}

impl Default for ActionBar {
    fn default() -> Self {
        Self::new()
    }
}

impl ParentElement for ActionBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.actions.extend(elements);
    }
}

impl RenderOnce for ActionBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let note = if self.tone == Tone::Danger {
            colors.danger
        } else {
            colors.ink_3
        };

        div()
            .w_full()
            .mt_2()
            .border_t_1()
            .border_color(colors.line)
            .bg(colors.surface)
            .py_3()
            .child(
                div()
                    .w_full()
                    .px_8()
                    .when(self.column, |row| row.max_w(u(STEP_COLUMN)).mx_auto())
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_ui()
                            .text_small()
                            .text_color(note)
                            .children(self.note),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .max_w_full()
                            .flex_wrap()
                            .justify_end()
                            .items_center()
                            .gap_2()
                            .children(self.actions),
                    ),
            )
    }
}
