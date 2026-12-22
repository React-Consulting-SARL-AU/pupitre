use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Entity, IntoElement, ParentElement, SharedString, Styled, Window, div,
    relative,
};
use ui::scale::u;
use ui::tokens::SPACE_GUTTER;
use ui::{
    ActionBar, ActiveTheme, Button, ButtonVariant, Callout, CalloutTone, FactList, IconName, Panel,
    StatusDot, StatusShape, StepFailure, Tone, TypeExt, WaitingNotice,
};

use super::harden::{AfterHarden, HardenOutcome};
use super::machine::Event;
use super::store::{Hardening, Onboarding};
use crate::i18n::{fill, t};
use crate::runtime::sudo::{Secured, SudoRefused};
use crate::views::install::duration::spoken;
use crate::views::install::progress::StepEntry;
use crate::views::install::step_row::step_row;
use crate::views::scaffold::{Screen, refused};
use crate::views::servers::sudo_fact;

fn retry(onboarding: &Entity<Onboarding>, server_id: &str, cx: &App) -> Button {
    let onboarding = onboarding.clone();
    let id = server_id.to_owned();

    Button::new("onboarding-harden-retry", t(cx).common.retry)
        .icon(IconName::RefreshCw)
        .on_click(move |_, _, cx| {
            onboarding.update(cx, |onboarding, cx| onboarding.harden(&id, cx));
        })
}

fn waiting(title: &'static str, detail: String, cx: &App) -> WaitingNotice {
    WaitingNotice::new("onboarding-harden-waiting", title)
        .detail(detail)
        .elapsed(spoken(cx))
}

/// "The app now connects with the account `dev`": the account in the data face, inside the sentence.
fn sentence(prefix: &'static str, account: &str, suffix: &'static str, cx: &App) -> gpui::Div {
    let colors = cx.theme().colors;

    // A suffix that is only punctuation sits against the account, as the sentence writes it.
    let joined = suffix.starts_with(['.', ',', ';', ':']);

    div()
        .flex()
        .flex_wrap()
        .line_height(relative(1.625))
        .text_color(colors.ink_3)
        .child(div().mr_1().child(prefix))
        .child(
            div()
                .font_data()
                .text_color(colors.ink_2)
                .child(account.to_owned()),
        )
        .child(div().when(!joined, |suffix| suffix.ml_1()).child(suffix))
}

fn outcome_view(
    onboarding: &Entity<Onboarding>,
    server_id: &str,
    outcome: &HardenOutcome,
    cx: &App,
) -> gpui::Div {
    let strings = t(cx);
    let words = &strings.onboarding;
    let colors = cx.theme().colors;
    let closed = outcome.harden.root_closed;
    let hardened = closed || outcome.harden.root_kept;

    let mut column = div().flex().flex_col().gap(u(SPACE_GUTTER));

    if hardened {
        let account = outcome
            .user
            .clone()
            .unwrap_or_else(|| outcome.harden.next_user.clone());

        column = column.child(
            Panel::new().child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div().mt(u(4.)).child(
                            if outcome.reconnected {
                                StatusDot::new(StatusShape::Filled, Tone::Ok)
                            } else {
                                StatusDot::new(StatusShape::Ringed, Tone::Warn)
                            }
                            .size(12.),
                        ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(colors.ink)
                                    .child(if closed {
                                        words.harden_root_closed_title
                                    } else {
                                        words.harden_root_kept_title
                                    }),
                            )
                            .child(div().mt_1().child(sentence(
                                words.harden_connected_prefix,
                                &account,
                                words.harden_connected_suffix,
                                cx,
                            )))
                            .children((!closed).then(|| {
                                div()
                                    .mt_1()
                                    .line_height(relative(1.625))
                                    .text_color(colors.ink_3)
                                    .child(words.harden_root_kept_detail)
                            })),
                    ),
            ),
        );
    } else {
        column = column
            .child(
                Callout::new(
                    CalloutTone::Warn,
                    outcome
                        .harden
                        .reason
                        .clone()
                        .unwrap_or_else(|| words.harden_no_reason.to_owned()),
                )
                .action(retry(onboarding, server_id, cx)),
            )
            .child(sentence(
                words.harden_root_open_prefix,
                &outcome.harden.next_user,
                words.harden_root_open_suffix,
                cx,
            ));
    }

    match &outcome.error {
        Some(AfterHarden::Call(error)) => {
            let again = onboarding.clone();
            let id = server_id.to_owned();

            column = column.child(
                refused("onboarding-harden-refused", error, cx)
                    .retry(t(cx).common.retry, move |_, cx| {
                        again.update(cx, |onboarding, cx| onboarding.harden(&id, cx))
                    }),
            );
        }
        Some(AfterHarden::Account { user }) => {
            column = column.child(
                Callout::new(
                    CalloutTone::Danger,
                    fill(words.refusal_harden_account, &[("user", user)]),
                )
                .fix(Some(words.refusal_harden_account_fix))
                .action(retry(onboarding, server_id, cx)),
            );
        }
        None => {}
    }

    column
}

/// The hardening's own steps, read with the install's step reader.
fn steps_list(steps: &[StepEntry], cx: &App) -> Option<AnyElement> {
    if steps.is_empty() {
        return None;
    }

    let now = Instant::now();

    Some(
        Panel::new()
            .list()
            .children(
                steps
                    .iter()
                    .map(|step| div().px_4().child(step_row(step, false, now, cx))),
            )
            .into_any_element(),
    )
}

/// The sudo password set once the app spoke as `dev`, or why it was not.
fn sudo_view(
    onboarding: &Entity<Onboarding>,
    server_id: &str,
    sudo: &Result<Secured, SudoRefused>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let strings = t(cx);
    let words = &strings.sudo;
    let colors = cx.theme().colors;

    let secured = match sudo {
        Ok(secured) => *secured,
        Err(refused) => {
            let (message, fix) = refused.said(strings);

            return Callout::new(CalloutTone::Danger, message)
                .fix(fix)
                .action(retry(onboarding, server_id, cx))
                .into_any_element();
        }
    };

    Panel::new()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(colors.ink)
                                .child(words.outcome_title),
                        )
                        .child(
                            div()
                                .mt_1()
                                .line_height(relative(1.625))
                                .text_color(colors.ink_3)
                                .child(words.outcome_detail),
                        ),
                )
                .child(FactList::new().wide(sudo_fact(server_id, window, cx)))
                .children(
                    (!secured.kept)
                        .then(|| Callout::new(CalloutTone::Warn, words.outcome_unkept).bare()),
                ),
        )
        .into_any_element()
}

/// Securing: a working account, the keys copied over, then root closed; who answers afterwards says how it went.
pub fn harden_step(
    onboarding: &Entity<Onboarding>,
    server_id: &str,
    server_name: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let strings = t(cx);
    let words = &strings.onboarding;
    let colors = cx.theme().colors;
    let held = onboarding.read(cx).hardening.clone();
    let state = &held;
    let restored = onboarding.read(cx).machine.restored.is_some();

    let mut screen = Screen::new("onboarding-harden", words.harden_title)
        .column()
        .plain()
        .eyebrow(server_name)
        .description(
            div()
                .text_color(colors.ink_3)
                .child(words.harden_description),
        );

    let mut finished = false;
    let steps = steps_list(&onboarding.read(cx).harden_steps, cx);

    match state {
        Hardening::Queued { .. } => {
            screen = screen
                .child(waiting(
                    words.harden_queued_title,
                    words.harden_queued_detail.to_owned(),
                    cx,
                ))
                .children(steps);
        }
        Hardening::Running { .. } | Hardening::Idle => {
            screen = screen
                .child(waiting(
                    words.harden_running_title,
                    words.harden_running_detail.to_owned(),
                    cx,
                ))
                .children(steps);
        }
        Hardening::Switching { user, .. } => {
            screen = screen
                .child(waiting(
                    words.harden_switching_title,
                    fill(words.harden_switching_detail, &[("user", user)]),
                    cx,
                ))
                .children(steps);
        }
        Hardening::Failed { error, .. } => {
            let again = onboarding.clone();
            let id = server_id.to_owned();

            finished = true;
            screen = screen.children(steps).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(SPACE_GUTTER))
                    .child(StepFailure::new(
                        "onboarding-harden-failure",
                        refused("onboarding-harden-failed", error, cx).retry(
                            strings.common.retry,
                            move |_, cx| {
                                again.update(cx, |onboarding, cx| onboarding.harden(&id, cx));
                            },
                        ),
                    ))
                    .child(
                        div()
                            .line_height(relative(1.625))
                            .text_color(colors.ink_3)
                            .child(words.harden_failed_open),
                    ),
            );
        }
        Hardening::Done { outcome, .. } => {
            finished = true;
            screen = screen
                .children(steps)
                .child(outcome_view(onboarding, server_id, outcome, cx))
                .children(
                    outcome
                        .sudo
                        .as_ref()
                        .map(|sudo| sudo_view(onboarding, server_id, sudo, window, cx)),
                );
        }
    }

    let label = match state {
        Hardening::Done { outcome, .. }
            if !(outcome.harden.root_closed || outcome.harden.root_kept) =>
        {
            words.harden_continue_open
        }
        Hardening::Failed { .. } => words.harden_continue_open,
        _ if restored => words.harden_to_data,
        _ => strings.onboarding.finish,
    };
    let note = match state {
        Hardening::Done { .. } => None,
        Hardening::Failed { .. } => Some(words.harden_failed_open),
        Hardening::Switching { .. } => Some(words.harden_switching_title),
        Hardening::Queued { .. } => Some(words.harden_queued_title),
        Hardening::Running { .. } | Hardening::Idle => Some(words.harden_running_title),
    };
    let next = onboarding.clone();
    let mut bar = ActionBar::new();

    if let Some(note) = note {
        bar = bar.note(note);
    }

    screen
        .footer(
            bar.child(
                Button::new("onboarding-harden-continue", label)
                    .icon(IconName::ArrowRight)
                    .variant(ButtonVariant::Inverse)
                    .disabled(!finished)
                    .on_click(move |_, _, cx| {
                        next.update(cx, |onboarding, cx| onboarding.send(Event::Hardened, cx));
                    }),
            ),
        )
        .into_any_element()
}

/// The end: which account the app now uses, and whether root is closed.
pub fn done_step(
    onboarding: &Entity<Onboarding>,
    server_id: &str,
    server_name: SharedString,
    fallback_user: String,
    cx: &App,
) -> AnyElement {
    let words = &t(cx).onboarding;
    let colors = cx.theme().colors;
    let outcome = match &onboarding.read(cx).hardening {
        Hardening::Done { outcome, .. } => Some(outcome.clone()),
        _ => None,
    };
    let closed = outcome
        .as_ref()
        .is_some_and(|outcome| outcome.harden.root_closed);
    let kept = outcome
        .as_ref()
        .is_some_and(|outcome| outcome.harden.root_kept);
    let hardened = closed || kept;
    let user = outcome
        .and_then(|outcome| outcome.user)
        .unwrap_or(fallback_user);
    let line = if closed {
        words.done_root_closed
    } else if kept {
        words.done_root_kept
    } else {
        words.done_root_open
    };

    let finish = onboarding.clone();
    let secure = onboarding.clone();
    let id = server_id.to_owned();

    Screen::new("onboarding-done", words.done_title)
        .column()
        .plain()
        .eyebrow(server_name)
        .child(
            Panel::new().child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div().mt(u(4.)).child(
                            if hardened {
                                StatusDot::new(StatusShape::Filled, Tone::Ok)
                            } else {
                                StatusDot::new(StatusShape::Ringed, Tone::Warn)
                            }
                            .size(12.),
                        ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .gap_1()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(colors.ink)
                                    .child(words.done_connected_as)
                                    .child(div().font_data().child(user)),
                            )
                            .child(
                                div()
                                    .mt_1()
                                    .line_height(relative(1.625))
                                    .text_color(colors.ink_3)
                                    .child(line),
                            )
                            .children((!hardened).then(|| {
                                div().mt_3().child(
                                    Button::new("onboarding-secure-again", words.secure_again)
                                        .icon(IconName::ShieldCheck)
                                        .size(ui::ButtonSize::Sm)
                                        .on_click(move |_, _, cx| {
                                            secure.update(cx, |onboarding, cx| {
                                                onboarding.secure(&id, cx);
                                            });
                                        }),
                                )
                            })),
                    ),
            ),
        )
        .child(Callout::new(CalloutTone::Info, words.done_ports).fix(Some(words.done_ports_detail)))
        .footer(
            ActionBar::new().child(
                Button::new("onboarding-finish", words.finish)
                    .icon(IconName::Check)
                    .variant(ButtonVariant::Inverse)
                    .on_click(move |_, _, cx| {
                        finish.update(cx, |onboarding, cx| onboarding.close(cx));
                    }),
            ),
        )
        .into_any_element()
}
