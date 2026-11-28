use gpui::{
    App, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
    prelude::FluentBuilder,
};
use ui::scale::u;
use ui::{ActiveTheme, Label, Logo, StatusDot, StatusShape, Tone, TypeExt};

use super::machine::{ServerStage, Step};
use crate::i18n::{Strings, fill, t};
use crate::views::band::window_band;

pub fn step_words(strings: &Strings, step: Step) -> &'static str {
    let words = &strings.onboarding;

    match step {
        Step::Server => words.step_server,
        Step::Inspection => words.step_inspection,
        Step::Agent => words.step_agent,
        Step::Restore => words.step_restore,
        Step::Catalog => words.step_catalog,
        Step::Config => words.step_config,
        Step::Install => words.step_install,
        Step::Harden => words.step_harden,
        Step::Data => words.step_data,
        Step::Done => words.step_done,
    }
}

fn stage_words(strings: &Strings, stage: ServerStage) -> &'static str {
    let words = &strings.onboarding;

    match stage {
        ServerStage::Pick => words.stage_pick,
        ServerStage::Add => words.stage_add,
        ServerStage::Key => words.stage_key,
    }
}

/// The steps this sequence goes through, the one under way breathing, and how far along it is.
#[derive(IntoElement)]
pub struct Rail {
    step: Step,
    steps: Vec<Step>,
    stage: Option<ServerStage>,
    server_name: Option<SharedString>,
}

impl Rail {
    pub fn new(
        step: Step,
        steps: Vec<Step>,
        stage: Option<ServerStage>,
        server_name: Option<SharedString>,
    ) -> Self {
        Self {
            step,
            steps,
            stage,
            server_name,
        }
    }
}

impl RenderOnce for Rail {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.onboarding;
        let colors = cx.theme().colors;
        let here = self
            .steps
            .iter()
            .position(|step| *step == self.step)
            .unwrap_or_default();
        let last = self.steps.len().saturating_sub(1);

        let progress = self.steps.iter().enumerate().map(|(index, step)| {
            let done = index < here;
            let current = index == here;
            let shape = if done {
                StatusShape::Filled
            } else if current {
                StatusShape::Breathing
            } else {
                StatusShape::Empty
            };

            // Dot and line tell done from ahead; dimming the name further would make it unreadable.
            let name = div()
                .text_color(if current { colors.ink } else { colors.ink_3 })
                .when(current, |name| name.font_weight(gpui::FontWeight::MEDIUM))
                .child(step_words(strings, *step));

            let stages = (*step == Step::Server && current)
                .then_some(self.stage)
                .flatten()
                .map(|stage| {
                    div().mt_1().flex().flex_col().gap(u(2.)).children(
                        ServerStage::ALL.into_iter().map(move |one| {
                            div()
                                .text_small()
                                .text_color(if one == stage {
                                    colors.ink_2
                                } else {
                                    colors.ink_4
                                })
                                .child(stage_words(strings, one))
                        }),
                    )
                });

            div()
                .flex()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .pt(u(6.))
                        .child(
                            StatusDot::new(shape, Tone::Neutral)
                                .size(12.)
                                .id(format!("onboarding-rail-{}", step.slug())),
                        )
                        .children((index != last).then(|| {
                            div().w(u(2.)).flex_1().bg(if done {
                                colors.ink_3
                            } else {
                                colors.line
                            })
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .pb_4()
                        .child(name)
                        .children(stages),
                )
        });

        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(u(240.))
            .h_full()
            .border_r_1()
            .border_color(colors.line)
            .bg(colors.surface)
            .px_6()
            .pb_6()
            .child(window_band())
            .child(
                div()
                    .mt_6()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(Logo::new(22.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(colors.ink)
                            .child(self.server_name.unwrap_or_else(|| words.this_server.into())),
                    ),
            )
            .child(div().mt(u(40.)).flex().flex_col().children(progress))
            .child(
                div()
                    .mt_auto()
                    .pt_8()
                    .child(Label::new(words.flow_progress))
                    .child(
                        div()
                            .mt_1()
                            .font_data()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(fill(
                                words.flow_step_count,
                                &[
                                    ("index", &(here + 1).to_string()),
                                    ("total", &self.steps.len().to_string()),
                                ],
                            )),
                    ),
            )
    }
}
