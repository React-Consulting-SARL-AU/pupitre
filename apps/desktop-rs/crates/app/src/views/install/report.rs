use std::rc::Rc;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder, relative,
};
use ui::scale::u;
use ui::tokens::SPACE_GUTTER;
use ui::{
    ActiveTheme, Button, Details, IconName, Inset, Panel, StatusDot, StatusShape, Tone, TypeExt,
};

use super::progress::{ModuleProgress, StepEntry, StepStatus};
use super::step_label::step_label;
use super::store::InstallResult;
use crate::i18n::{self, fill, t};

pub type OnReplay = Rc<dyn Fn(&str, &mut Window, &mut App)>;

fn failed_step<'a>(modules: &'a [ModuleProgress], module: &str) -> Option<&'a StepEntry> {
    let steps = &modules.iter().find(|one| one.id == module)?.steps;

    steps
        .iter()
        .find(|step| step.status == StepStatus::Fail)
        .or_else(|| steps.iter().find(|step| step.replay.is_some()))
}

fn warnings_of(modules: &[ModuleProgress], module: &str) -> Vec<String> {
    modules
        .iter()
        .find(|one| one.id == module)
        .map(|one| {
            one.steps
                .iter()
                .filter(|step| step.status != StepStatus::Fail)
                .filter_map(|step| step.message.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// The verdict: each failure plainly with its own retry, each warning, or that everything is in place.
pub fn report(
    result: &InstallResult,
    modules: &[ModuleProgress],
    name_of: &dyn Fn(&str) -> String,
    replaying: Option<&str>,
    on_replay: OnReplay,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let locale = i18n::locale(cx);
    let words = &t(cx).install;
    let small = || {
        div()
            .font_ui()
            .text_small()
            .line_height(relative(1.625))
            .text_color(colors.ink_3)
    };

    let failures = result.failed.iter().map(|module| {
        let step = failed_step(modules, module);
        let id = module.clone();
        let replay = on_replay.clone();
        let detail = step
            .filter(|step| step.message.is_some() || step.replay.is_some())
            .map(|step| {
                Details::new(format!("install-failed-{module}"), words.details)
                    .when_some(step.message.clone(), |details, message| {
                        details.child(
                            div()
                                .font_data()
                                .text_small()
                                .child(format!("{} : {message}", step.step)),
                        )
                    })
                    .when_some(step.replay.clone(), |details, replay| {
                        details.child(
                            div()
                                .mt_1()
                                .font_data()
                                .text_small()
                                .text_color(colors.ink_3)
                                .child(replay),
                        )
                    })
            });

        div()
            .debug_selector({
                let id = id.clone();
                move || format!("install-failed-{id}")
            })
            .child(
                Panel::new().inset(Inset::Sm).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .mt_1()
                                .child(StatusDot::new(StatusShape::Struck, Tone::Danger).size(10.)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .font_ui()
                                        .text_color(colors.ink)
                                        .child(fill(words.failed, &[("name", &name_of(module))])),
                                )
                                .when_some(step, |column, step| {
                                    column.child(small().mt_0p5().child(fill(
                                        words.failed_at,
                                        &[("step", &step_label(locale, &step.step))],
                                    )))
                                })
                                .children(detail.map(|detail| div().mt_1().child(detail))),
                        )
                        .child(
                            Button::new(format!("install-replay-{module}"), words.replay)
                                .icon(IconName::RotateCcw)
                                .loading(replaying == Some(module.as_str()))
                                .on_click(move |_, window, cx| replay(&id, window, cx)),
                        ),
                ),
            )
    });

    let warnings = result.warned.iter().map(|module| {
        let id = module.clone();

        div()
            .debug_selector(move || format!("install-warned-{id}"))
            .flex()
            .items_start()
            .gap_2()
            .text_color(colors.ink_2)
            .child(
                div()
                    .mt_1()
                    .child(StatusDot::new(StatusShape::Ringed, Tone::Warn).size(10.)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .font_ui()
                            .child(fill(words.warned, &[("name", &name_of(module))])),
                    )
                    .children(
                        warnings_of(modules, module)
                            .into_iter()
                            .map(|warning| small().child(warning)),
                    ),
            )
    });

    let all_done = (result.failed.is_empty() && result.warned.is_empty()).then(|| {
        div()
            .debug_selector(|| "install-all-done".to_owned())
            .flex()
            .items_center()
            .gap_2()
            .font_ui()
            .text_color(colors.ink)
            .child(StatusDot::new(StatusShape::Filled, Tone::Ok).size(10.))
            .child(words.all_done)
    });

    div()
        .flex()
        .flex_col()
        .gap(u(SPACE_GUTTER))
        .children(failures)
        .child(div().flex().flex_col().gap_1p5().children(warnings))
        .children(all_done)
        .child(
            Details::new("install-report-path", words.details).child(
                div()
                    .font_data()
                    .text_small()
                    .child(result.report_path.clone()),
            ),
        )
        .into_any_element()
}
