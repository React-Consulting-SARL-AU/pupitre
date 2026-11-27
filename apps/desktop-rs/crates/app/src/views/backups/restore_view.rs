//! The pieces a restore draws, shared by a server's revert and the onboarding's restore and data steps.

use std::time::Instant;

use contract::schema::BackupRestoreDataResult;
use gpui::{AnyElement, App, FontWeight, IntoElement, ParentElement, Styled, div};
use ui::{
    ActiveTheme, Callout, CalloutTone, Fact, FactList, Inset, Panel, ServiceLogo, StatusDot,
    TypeExt,
};

use crate::i18n::{locale, t};
use crate::views::install::progress::ModuleProgress;
use crate::views::install::status::{Wording, module_look, module_said};
use crate::views::install::step_row::step_row;

const LOGO: f32 = 20.;

/// Electron's `InstallProgress`: one row per module and its steps, read as a backup, a restore or an install.
pub fn progress(
    modules: &[ModuleProgress],
    wording: Wording,
    name_of: &dyn Fn(&str) -> String,
    cx: &App,
) -> AnyElement {
    let now = Instant::now();
    let colors = cx.theme().colors;
    let words = &t(cx).install;

    Panel::new()
        .list()
        .children(modules.iter().map(|module| {
            let name = name_of(&module.id);
            let (shape, tone) = module_look(module.status);

            div()
                .flex()
                .gap_3()
                .px_4()
                .py_3()
                .child(ServiceLogo::new(Some(&module.id), name.clone(), LOGO))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(StatusDot::new(shape, tone).size(10.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.ink)
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_small()
                                        .text_color(colors.ink_3)
                                        .child(module_said(words, module.status, wording)),
                                ),
                        )
                        .children(
                            module
                                .steps
                                .iter()
                                .map(|step| step_row(step, true, now, cx)),
                        ),
                )
        }))
        .into_any_element()
}

/// Electron's `BackupsRestoreResult`: what came back, what did not and why, and the projects started.
pub fn restore_result(
    result: &BackupRestoreDataResult,
    headline: String,
    cx: &App,
) -> Vec<AnyElement> {
    let words = &t(cx).backups;
    let colors = cx.theme().colors;
    // Warnings say why each part was missed; the bare failed list is only a fallback.
    let missed = if result.warnings.is_empty() {
        &result.failed
    } else {
        &result.warnings
    };
    let mut shown = vec![Callout::new(CalloutTone::Ok, headline).into_any_element()];

    if !missed.is_empty() {
        shown.push(
            Callout::new(
                CalloutTone::Warn,
                locale(cx).plural(words.result_missed, missed.len()),
            )
            .into_any_element(),
        );
        shown.push(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pl_4()
                .children(missed.iter().map(|line| {
                    div()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_2)
                        .child(line.clone())
                }))
                .into_any_element(),
        );
    }

    let started = Fact::new(words.result_started, result.started.len().to_string());
    let started = if result.started.is_empty() {
        started
    } else {
        started.detail(result.started.join(", "))
    };

    shown.push(
        Panel::new()
            .inset(Inset::Lg)
            .child(
                FactList::new()
                    .columns(2)
                    .child(Fact::new(
                        words.result_restored,
                        result.restored.len().to_string(),
                    ))
                    .child(started),
            )
            .into_any_element(),
    );

    shown
}
