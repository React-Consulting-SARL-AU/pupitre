use contract::schema::{ProbeResult, ProbeResultVerdictKind};
use gpui::{
    AnyElement, App, Entity, IntoElement, ParentElement, SharedString, Styled, div, relative,
};
use ui::scale::u;
use ui::tokens::{RADIUS_SM, SPACE_GUTTER};
use ui::{
    ActionBar, ActiveTheme, Button, ButtonVariant, Callout, CalloutTone, Fact, FactList, IconName,
    Inset, Label, Panel, StatusDot, StatusShape, Tone, TypeExt, WaitingNotice,
};

use super::machine::Event;
use super::store::{Inspection, Onboarding, ProbeRefusal};
use crate::format::{disk, memory};
use crate::i18n::{Strings, fill, locale, t};
use crate::views::install::duration::spoken;
use crate::views::scaffold::{Screen, said};

/// The machine's report: printed as the probe wrote it, then the gestures that report allows.
pub fn inspection_step(
    onboarding: &Entity<Onboarding>,
    server_id: &str,
    server_name: SharedString,
    cx: &App,
) -> AnyElement {
    let strings = t(cx);
    let words = &strings.onboarding;
    let inspection = onboarding.read(cx).inspection.clone();

    let screen = Screen::new("onboarding-inspection", words.inspection_title)
        .column()
        .plain()
        .eyebrow(server_name);

    match inspection {
        Inspection::Done {
            server_id: probed,
            probe,
        } if probed == server_id => screen
            .child(verdict(&probe, cx))
            .footer(ActionBar::new().child(actions(onboarding, &probe, cx)))
            .into_any_element(),
        Inspection::Failed {
            server_id: probed,
            refusal,
        } if probed == server_id => {
            let (message, fix) = refusal_words(strings, &refusal);
            let again = onboarding.clone();
            let id = server_id.to_owned();

            screen
                .child(
                    Callout::new(CalloutTone::Danger, message).fix(fix).action(
                        Button::new("onboarding-inspection-rerun", words.inspection_rerun)
                            .icon(IconName::RefreshCw)
                            .on_click(move |_, _, cx| {
                                again.update(cx, |onboarding, cx| onboarding.inspect(&id, cx));
                            }),
                    ),
                )
                .footer(ActionBar::new().child(pick_another(onboarding, cx)))
                .into_any_element()
        }
        _ => screen
            .child(
                WaitingNotice::new(
                    "onboarding-inspection-waiting",
                    words.inspection_waiting_title,
                )
                .detail(words.inspection_waiting_detail)
                .elapsed(spoken(cx)),
            )
            .footer(ActionBar::new().child(pick_another(onboarding, cx)))
            .into_any_element(),
    }
}

fn refusal_words(strings: &Strings, refusal: &ProbeRefusal) -> (String, Option<String>) {
    let words = &strings.onboarding;

    match refusal {
        ProbeRefusal::Call(error) => {
            let (message, fix) = said(strings, error);

            (message.to_string(), fix.map(|fix| fix.to_string()))
        }
        ProbeRefusal::Shell(agent_client::probe::ProbeFailure::Timeout { after }) => (
            fill(
                words.refusal_probe_timeout,
                &[("seconds", &after.as_secs().to_string())],
            ),
            Some(words.refusal_probe_timeout_fix.to_owned()),
        ),
        ProbeRefusal::Shell(agent_client::probe::ProbeFailure::Unreachable { detail })
            if !detail.is_empty() =>
        {
            (
                fill(words.refusal_probe_failed_detail, &[("detail", detail)]),
                Some(words.refusal_probe_failed_fix.to_owned()),
            )
        }
        ProbeRefusal::Shell(agent_client::probe::ProbeFailure::Unreachable { .. }) => (
            words.refusal_probe_failed.to_owned(),
            Some(words.refusal_probe_failed_fix.to_owned()),
        ),
        ProbeRefusal::Shell(agent_client::probe::ProbeFailure::Unreadable) => (
            words.refusal_probe_unreadable.to_owned(),
            Some(words.refusal_probe_unreadable_fix.to_owned()),
        ),
    }
}

fn pick_another(onboarding: &Entity<Onboarding>, cx: &App) -> Button {
    let onboarding = onboarding.clone();

    Button::new(
        "onboarding-pick-another",
        t(cx).onboarding.inspection_pick_another,
    )
    .icon(IconName::Server)
    .variant(ButtonVariant::Discreet)
    .on_click(move |_, _, cx| {
        onboarding.update(cx, |onboarding, cx| onboarding.send(Event::PickAnother, cx));
    })
}

/// Prints `reasons` and `fixes` verbatim: they describe the machine that answered.
fn verdict(probe: &ProbeResult, cx: &App) -> Panel {
    let strings = t(cx);
    let words = &strings.onboarding;
    let colors = cx.theme().colors;
    let kind = probe.verdict.kind;

    let (shape, tone, title, lead) = match kind {
        ProbeResultVerdictKind::Bare => (
            StatusShape::Empty,
            Tone::Neutral,
            words.verdict_bare_title,
            words.verdict_bare_lead,
        ),
        ProbeResultVerdictKind::Managed => (
            StatusShape::Filled,
            Tone::Ok,
            words.verdict_managed_title,
            words.verdict_managed_lead,
        ),
        ProbeResultVerdictKind::Occupied => (
            StatusShape::Ringed,
            Tone::Warn,
            words.verdict_occupied_title,
            words.verdict_occupied_lead,
        ),
        ProbeResultVerdictKind::Incompatible => (
            StatusShape::Struck,
            Tone::Danger,
            words.verdict_incompatible_title,
            words.verdict_incompatible_lead,
        ),
    };

    // Their only reason restates the title; printing it again reads as a fault.
    let restated = matches!(
        kind,
        ProbeResultVerdictKind::Bare | ProbeResultVerdictKind::Managed
    );
    let reading = locale(cx);

    let mut panel = Panel::new().inset(Inset::Lg).gap(u(SPACE_GUTTER)).child(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(StatusDot::new(shape, tone).size(12.))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.ink)
                            .child(title),
                    )
                    .children(probe.agent_version.as_ref().map(|version| {
                        div()
                            .font_data()
                            .text_color(colors.ink_3)
                            .child(format!("pupitred {version}"))
                    })),
            )
            .child(
                div()
                    .line_height(relative(1.625))
                    .text_color(colors.ink_3)
                    .child(lead),
            ),
    );

    if kind == ProbeResultVerdictKind::Bare {
        panel = panel.child(
            div().rounded(u(RADIUS_SM)).bg(colors.sunken).p_4().child(
                FactList::new()
                    .child(Fact::new(
                        words.summary_distribution,
                        format!("{} {}", probe.os, probe.version).trim().to_owned(),
                    ))
                    .child(Fact::token(
                        "inspection-architecture",
                        words.summary_architecture,
                        probe.arch.clone(),
                    ))
                    .child(Fact::new(
                        words.summary_memory,
                        memory(reading, Some(probe.ram_mb)),
                    ))
                    .child(Fact::new(
                        words.summary_disk_free,
                        disk(reading, probe.disk_free_gb),
                    )),
            ),
        );
    }

    if kind == ProbeResultVerdictKind::Managed {
        panel = panel.child(div().text_color(colors.ink_2).child(
            if probe.verdict.up_to_date == Some(false) {
                words.verdict_update_available
            } else {
                words.verdict_up_to_date
            },
        ));
    }

    if !probe.verdict.reasons.is_empty() && !restated {
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(Label::new(words.verdict_reasons_label))
                .children(probe.verdict.reasons.iter().map(|reason| {
                    div()
                        .border_l_2()
                        .border_color(colors.line_strong)
                        .pl_3()
                        .line_height(relative(1.625))
                        .text_color(colors.ink)
                        .child(reason.clone())
                })),
        );
    }

    if !probe.verdict.fixes.is_empty() {
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .rounded(u(RADIUS_SM))
                .bg(colors.sunken)
                .p_4()
                .child(Label::new(words.verdict_fixes_label))
                .children(probe.verdict.fixes.iter().map(|fix| {
                    div()
                        .line_height(relative(1.625))
                        .text_color(colors.ink_2)
                        .child(fix.clone())
                })),
        );
    }

    panel
}

fn actions(onboarding: &Entity<Onboarding>, probe: &ProbeResult, cx: &App) -> gpui::Div {
    let words = &t(cx).onboarding;
    let kind = probe.verdict.kind;
    let behind = probe.verdict.up_to_date == Some(false);
    let send = |id: &'static str, label: &'static str, icon, variant, event: Event| {
        let onboarding = onboarding.clone();

        Button::new(id, label)
            .icon(icon)
            .variant(variant)
            .on_click(move |_, _, cx| {
                let event = event.clone();

                onboarding.update(cx, |onboarding, cx| onboarding.send(event, cx));
            })
    };

    let row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap_2()
        .child(pick_another(onboarding, cx));

    // Any other button would promise an install an incompatible machine cannot take.
    if kind == ProbeResultVerdictKind::Incompatible {
        return row;
    }

    row.children((kind == ProbeResultVerdictKind::Bare).then(|| {
        send(
            "onboarding-install",
            words.inspection_install,
            IconName::Download,
            ButtonVariant::Inverse,
            Event::NeedsAgent,
        )
    }))
    .children(
        (kind == ProbeResultVerdictKind::Managed && behind).then(|| {
            send(
                "onboarding-update",
                words.inspection_update,
                IconName::RefreshCw,
                ButtonVariant::Inverse,
                Event::NeedsAgent,
            )
        }),
    )
    .children((kind == ProbeResultVerdictKind::Managed).then(|| {
        send(
            "onboarding-continue",
            words.inspection_continue,
            IconName::ArrowRight,
            if behind {
                ButtonVariant::Default
            } else {
                ButtonVariant::Inverse
            },
            Event::Inspected,
        )
    }))
    .children((kind == ProbeResultVerdictKind::Occupied).then(|| {
        send(
            "onboarding-install-anyway",
            words.inspection_install_anyway,
            IconName::Download,
            ButtonVariant::Default,
            Event::NeedsAgent,
        )
    }))
}
