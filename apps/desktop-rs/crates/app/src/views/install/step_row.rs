use std::time::Instant;

use gpui::{
    AnyElement, App, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder, relative,
};
use ui::{ActiveTheme, StatusDot, TypeExt};

use super::duration::human_ms;
use super::progress::{StepEntry, StepStatus};
use super::status::step_look;
use super::step_label::step_label;
use crate::i18n::{self, t};

/// What a step is waiting on, counted from when it started here; the agent's `ms: 0` would read as no time.
pub fn waited(step: &StepEntry, now: Instant) -> u64 {
    step.since.map_or(0, |since| {
        now.saturating_duration_since(since).as_millis() as u64
    })
}

pub fn duration(text: String, cx: &App) -> AnyElement {
    div()
        .flex_none()
        .font_data()
        .text_small()
        .text_color(cx.theme().colors.ink_3)
        .child(text)
        .into_any_element()
}

/// One step: its words, its id when the words differ, the agent's line under it, its time.
pub fn step_row(step: &StepEntry, with_id: bool, now: Instant, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let locale = i18n::locale(cx);
    let words = &t(cx).install;
    let (shape, tone, _) = step_look(step, words);
    let label = step_label(locale, &step.step);
    let failed = step.status == StepStatus::Fail;
    let shows_id = with_id && label != step.step;
    let spent = if step.status == StepStatus::Start {
        waited(step, now)
    } else {
        step.ms
    };

    div()
        .flex()
        .items_center()
        .gap_2()
        .py_1p5()
        .pl_1()
        .child(StatusDot::new(shape, tone).size(9.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .truncate()
                                .font_ui()
                                .text_small()
                                .text_color(colors.ink_2)
                                .child(label),
                        )
                        .when(shows_id, |line| {
                            line.child(
                                div()
                                    .truncate()
                                    .font_data()
                                    .text_caption()
                                    .text_color(colors.ink_3)
                                    .child(step.step.clone()),
                            )
                        }),
                )
                .when_some(step.message.clone(), |column, message| {
                    let line = div()
                        .text_small()
                        .line_height(relative(1.625))
                        .child(message);

                    column.child(if failed {
                        line.font_data().text_color(colors.danger)
                    } else {
                        line.font_ui().text_color(colors.warn)
                    })
                }),
        )
        .child(duration(human_ms(locale, spent), cx))
        .into_any_element()
}
