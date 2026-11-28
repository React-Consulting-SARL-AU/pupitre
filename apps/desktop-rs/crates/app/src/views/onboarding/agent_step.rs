use gpui::{
    AnyElement, App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, div,
};
use platform::{EnrollmentSummary, ReleaseChannel};
use ui::scale::u;
use ui::tokens::SPACE_GUTTER;
use ui::{
    ActionBar, ActiveTheme, Button, ButtonVariant, IconName, Panel, PhaseState, StatusDot,
    StatusShape, StepFailure, Tone, TypeExt, WaitingNotice,
};

use super::delivery::{Delivered, Delivery, SendPhase};
use super::machine::Event;
use super::store::Onboarding;
use crate::format::decimal;
use crate::i18n::{Strings, locale, t};
use crate::views::install::duration::spoken;
use crate::views::scaffold::{Screen, refused};

const MEGABYTE: f64 = 1024. * 1024.;

fn phase_words(strings: &Strings, phase: SendPhase) -> &'static str {
    let words = &strings.onboarding;

    match phase {
        SendPhase::Reading => words.agent_phase_reading,
        SendPhase::Enrolling => words.agent_phase_enrolling,
        SendPhase::Sending => words.agent_phase_sending,
        SendPhase::Starting => words.agent_phase_starting,
    }
}

fn sending(current: SendPhase, cx: &App) -> WaitingNotice {
    let strings = t(cx);
    let here = SendPhase::ALL.iter().position(|phase| *phase == current);

    SendPhase::ALL.iter().enumerate().fold(
        WaitingNotice::new(
            "onboarding-agent-sending",
            strings.onboarding.agent_sending_title,
        )
        .detail(strings.onboarding.agent_sending_detail)
        .elapsed(spoken(cx)),
        |notice, (index, phase)| {
            let state = match here {
                Some(here) if index < here => PhaseState::Done,
                Some(here) if index == here => PhaseState::Running,
                _ => PhaseState::Ahead,
            };

            notice.phase(phase_words(strings, *phase), state)
        },
    )
}

/// A done line: the green dot, what holds, then its particulars in the data face.
fn held_line(id: &'static str, title: &'static str, detail: String, cx: &App) -> Panel {
    let colors = cx.theme().colors;

    Panel::new().child(
        div()
            .debug_selector(move || id.to_owned())
            .flex()
            .items_start()
            .gap_3()
            .child(
                div()
                    .mt(u(4.))
                    .child(StatusDot::new(StatusShape::Filled, Tone::Ok).size(12.)),
            )
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.ink)
                            .child(title),
                    )
                    .child(
                        div()
                            .mt_1()
                            .font_data()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(detail),
                    ),
            ),
    )
}

/// Never shows the enrolment token: it stays with the account.
fn enrollment_note(enrollment: &EnrollmentSummary, cx: &App) -> Panel {
    let channel = match enrollment.channel {
        ReleaseChannel::Stable => "stable",
        ReleaseChannel::Beta => "beta",
    };

    held_line(
        "onboarding-enrolled",
        t(cx).onboarding.enrollment_title,
        format!(
            "{} · pupitred {} · {channel}",
            enrollment.server_id, enrollment.version
        ),
        cx,
    )
}

fn in_place(delivered: &Delivered, cx: &App) -> Panel {
    let units = &t(cx).format;
    let size = decimal(locale(cx), delivered.bytes as f64 / MEGABYTE, 1);

    held_line(
        "onboarding-agent-in-place",
        t(cx).onboarding.agent_in_place,
        format!(
            "{} · linux-{} · {size} {} · sha256 {}",
            delivered.path, delivered.arch, units.unit_mb, delivered.sha256
        ),
        cx,
    )
}

/// Placing the agent: what the delivery is doing, then where the binary landed and who enrolled it.
pub fn agent_step(
    onboarding: &Entity<Onboarding>,
    server_name: SharedString,
    cx: &App,
) -> AnyElement {
    let strings = t(cx);
    let words = &strings.onboarding;
    let delivery = onboarding.read(cx).delivery.clone();
    let sent = matches!(delivery, Delivery::Sent(_));

    let next = onboarding.clone();
    let screen = Screen::new("onboarding-agent", words.agent_title)
        .column()
        .plain()
        .eyebrow(server_name)
        .footer(
            ActionBar::new().child(
                Button::new("onboarding-agent-continue", words.agent_read_catalog)
                    .icon(IconName::ArrowRight)
                    .variant(ButtonVariant::Inverse)
                    .disabled(!sent)
                    .on_click(move |_, _, cx| {
                        next.update(cx, |onboarding, cx| onboarding.send(Event::AgentSent, cx));
                    }),
            ),
        );

    let body = match &delivery {
        Delivery::Idle => sending(SendPhase::Reading, cx).into_any_element(),
        Delivery::Sending(phase) => sending(*phase, cx).into_any_element(),
        Delivery::Failed(error) => {
            let again = onboarding.clone();

            StepFailure::new(
                "onboarding-agent-failure",
                refused("onboarding-agent-refused", error, cx)
                    .retry(strings.common.retry, move |_, cx| {
                        again.update(cx, |onboarding, cx| onboarding.send_agent(cx))
                    }),
            )
            .into_any_element()
        }
        Delivery::Sent(delivered) => div()
            .flex()
            .flex_col()
            .gap(u(SPACE_GUTTER))
            .children(
                delivered
                    .enrollment
                    .as_ref()
                    .map(|enrollment| enrollment_note(enrollment, cx)),
            )
            .child(in_place(delivered, cx))
            .into_any_element(),
    };

    screen.child(body).into_any_element()
}
