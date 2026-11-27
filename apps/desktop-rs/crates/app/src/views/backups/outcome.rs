use gpui::{App, Entity, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder, px};
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, IconName, Inset, Panel,
    Section, StatusDot, StatusShape, Tone, TypeExt, WaitingNotice,
};

use crate::i18n::{fill, locale, t};
use crate::views::backups::store::{BackupsPage, Run, Step};
use crate::views::backups::words::weight;
use crate::views::install::duration::spoken;
use crate::views::scaffold::refused;

/// Electron's `BackupsRunOutcome`: the run as it goes, then what it left in the bucket.
pub fn outcome_section(
    page: &Entity<BackupsPage>,
    held: &BackupsPage,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let words = &t(cx).backups;
    let mut section = Section::new(words.run_title);

    match &held.run {
        Run::Idle => return None,
        Run::Running => {
            section = section.child(
                WaitingNotice::new("backup-run-waiting", words.run_running).elapsed(spoken(cx)),
            );
        }
        Run::Failed(error) => {
            let rerun = page.clone();

            section = section.action(dismiss(page, cx)).child(
                refused("backup-run-refused", error, cx).retry(t(cx).common.retry, move |_, cx| {
                    rerun.update(cx, |page, cx| page.run_now(None, cx));
                }),
            );
        }
        Run::Done(result) => {
            let tone = if result.warnings.is_empty() {
                CalloutTone::Ok
            } else {
                CalloutTone::Warn
            };

            section = section
                .action(dismiss(page, cx))
                .child(Callout::new(
                    tone,
                    fill(
                        words.run_done,
                        &[("weight", &weight(locale(cx), result.bytes))],
                    ),
                ))
                .children(
                    result
                        .warnings
                        .iter()
                        .map(|warning| Callout::new(CalloutTone::Warn, warning.clone())),
                )
                .when(!result.declared, |section| {
                    section.child(Callout::new(CalloutTone::Info, words.run_undeclared))
                });
        }
    }

    if !held.steps.is_empty() {
        section = section.child(steps(&held.steps, cx));
    }

    Some(section)
}

fn dismiss(page: &Entity<BackupsPage>, cx: &App) -> Button {
    let page = page.clone();

    Button::new("backup-run-dismiss", t(cx).backups.run_dismiss)
        .icon(IconName::X)
        .size(ButtonSize::Sm)
        .variant(ButtonVariant::Discreet)
        .on_click(move |_, _, cx| page.update(cx, |page, cx| page.dismiss_run(cx)))
}

/// One line per part the run took, as the agent names its steps.
fn steps(steps: &[Step], cx: &App) -> impl IntoElement + use<> {
    let colors = cx.theme().colors;

    Panel::new()
        .inset(Inset::Md)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(steps.iter().map(|step| {
                    let (shape, tone) = match step.status.as_str() {
                        "start" => (StatusShape::Breathing, Tone::Neutral),
                        "fail" => (StatusShape::Filled, Tone::Danger),
                        "skip" => (StatusShape::Empty, Tone::Neutral),
                        "warn" => (StatusShape::Filled, Tone::Warn),
                        _ => (StatusShape::Filled, Tone::Ok),
                    };

                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(StatusDot::new(shape, tone).size(9.))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_data()
                                        .text_small()
                                        .text_color(colors.ink_2)
                                        .child(step.step.clone()),
                                ),
                        )
                        .when_some(step.message.clone(), |line, message| {
                            line.child(
                                div()
                                    .pl_4()
                                    .font_data()
                                    .text_caption()
                                    .text_color(if step.status == "fail" {
                                        colors.danger
                                    } else {
                                        colors.ink_3
                                    })
                                    .child(message),
                            )
                        })
                })),
        )
}
