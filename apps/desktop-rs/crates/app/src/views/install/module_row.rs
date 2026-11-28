use std::time::Instant;

use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, div,
    prelude::FluentBuilder, relative,
};
use ui::scale::u;
use ui::service_logo::plate_of;
use ui::{ActiveTheme, Details, ServiceLogo, StatusDot, TypeExt};

use super::duration::human_ms;
use super::progress::{ModuleProgress, ModuleStatus, StepStatus};
use super::status::{Wording, module_look, module_said};
use super::step_label::step_label;
use super::step_row::{duration, step_row, waited};
use crate::i18n::{self, fill, t};

const LOGO: f32 = 20.;

/// Past this, a step's wait says that a cut link may be what holds it.
pub const PATIENCE_MS: u64 = 180_000;

/// One module of the run: its state, the step under way, and the crossed steps folded under it.
pub fn module_row(
    module: &ModuleProgress,
    name: &str,
    wording: Wording,
    now: Instant,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let locale = i18n::locale(cx);
    let words = &t(cx).install;
    let (shape, tone) = module_look(module.status);
    let said = module_said(words, module.status, wording);
    let current = module
        .steps
        .iter()
        .find(|step| step.status == StepStatus::Start);
    let crossed: Vec<_> = module
        .steps
        .iter()
        .filter(|step| step.status != StepStatus::Start)
        .collect();
    let replay = module.steps.iter().find_map(|step| step.replay.clone());
    let running_for = module
        .steps
        .iter()
        .filter_map(|step| step.since)
        .min()
        .map_or(0, |since| {
            now.saturating_duration_since(since).as_millis() as u64
        });
    let shown_ms = if module.status == ModuleStatus::Running {
        module.ms + running_for
    } else {
        module.ms
    };
    let id = module.id.clone();

    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .min_h(u(plate_of(LOGO)))
        .child(StatusDot::new(shape, tone).size(10.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_ui()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.ink)
                .child(name.to_owned()),
        )
        .child(
            div()
                .flex_none()
                .font_ui()
                .text_small()
                .text_color(colors.ink_3)
                .child(said),
        )
        .when(shown_ms > 0, |head| {
            head.child(duration(human_ms(locale, shown_ms), cx))
        });

    let under_way = current.map(|step| {
        let wait = waited(step, now);

        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .mt_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .font_ui()
                    .text_small()
                    .text_color(colors.ink_3)
                    .child(fill(
                        words.step_at,
                        &[("index", &(crossed.len() + 1).to_string())],
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(colors.ink_2)
                            .child(step_label(locale, &step.step)),
                    )
                    .child(duration(human_ms(locale, wait), cx)),
            )
            .when(wait >= PATIENCE_MS, |column| {
                column.child(
                    div()
                        .debug_selector(|| "install-patience".to_owned())
                        .mt_1()
                        .font_ui()
                        .text_small()
                        .line_height(relative(1.625))
                        .text_color(colors.ink_3)
                        .child(words.step_long),
                )
            })
    });

    let folded = (!crossed.is_empty()).then(|| {
        div().mt_1().child(
            Details::new(format!("install-steps-{id}"), words.details)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .border_l_1()
                        .border_color(colors.line)
                        .pl_3()
                        .children(crossed.iter().map(|step| step_row(step, true, now, cx))),
                )
                .when_some(replay, |details, replay| {
                    details.child(
                        div()
                            .mt_1()
                            .font_data()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(replay),
                    )
                }),
        )
    });

    div()
        .debug_selector(move || format!("install-module-{id}"))
        .flex()
        .gap_3()
        .px_4()
        .py_3()
        .child(ServiceLogo::new(Some(&module.id), name.to_owned(), LOGO))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(head)
                .children(under_way)
                .children(folded),
        )
        .into_any_element()
}
