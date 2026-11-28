use std::time::SystemTime;

use contract::FREE_SERVERS;
use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder};
use platform::{RightSource, SUPPORT_CONTACT, UsageRight};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, IconName, Panel, StatusDot, StatusShape, Tone,
    TypeExt,
};

use crate::format::{day, since};
use crate::i18n::{Strings, fill, locale, t};
use crate::runtime::contact_support;

fn look(usage: &UsageRight, strings: &Strings) -> (StatusShape, Tone, &'static str) {
    let words = &strings.account;

    match usage {
        UsageRight::Granted {
            source: RightSource::Development,
            ..
        } => (
            StatusShape::Empty,
            Tone::Neutral,
            words.usage_look_development,
        ),
        UsageRight::Granted {
            source: RightSource::Platform,
            ..
        } => (StatusShape::Filled, Tone::Ok, words.usage_look_valid),
        UsageRight::Granted { .. } => (StatusShape::Ringed, Tone::Warn, words.usage_look_cached),
        UsageRight::Suspended { .. } => (
            StatusShape::Struck,
            Tone::Danger,
            words.usage_look_suspended,
        ),
        UsageRight::Stale { .. } => (StatusShape::Struck, Tone::Danger, words.usage_look_stale),
        UsageRight::Unlicensed { .. } => {
            (StatusShape::Empty, Tone::Warn, words.usage_look_unlicensed)
        }
        UsageRight::Absent { .. } => (StatusShape::Empty, Tone::Warn, words.usage_look_none),
    }
}

fn ago(stamp: Option<&str>, cx: &App) -> String {
    stamp
        .and_then(|stamp| chrono::DateTime::parse_from_rfc3339(stamp).ok())
        .map(|moment| since(locale(cx), SystemTime::from(moment), SystemTime::now()))
        .unwrap_or_default()
}

fn detail(usage: &UsageRight, checked_at: Option<&str>, cx: &App) -> String {
    let words = &t(cx).account;

    match usage {
        UsageRight::Granted {
            source: RightSource::Development,
            ..
        } => words.usage_development.to_owned(),
        UsageRight::Granted { .. } => fill(words.usage_checked, &[("since", &ago(checked_at, cx))]),
        UsageRight::Stale { since, .. } => {
            fill(words.usage_stale, &[("since", &ago(Some(since), cx))])
        }
        UsageRight::Suspended { .. } => words.usage_suspended.to_owned(),
        UsageRight::Unlicensed { servers, .. } => fill(
            words.usage_unlicensed,
            &[
                ("used", &servers.used.to_string()),
                ("free", &FREE_SERVERS.to_string()),
                ("support", SUPPORT_CONTACT),
            ],
        ),
        UsageRight::Absent { .. } => words.usage_none.to_owned(),
    }
}

/// Electron's `AccountUsageNotice`: whether this computer may install and update, and the one way forward.
/// Only the platform lifts a suspension or grants a licence: both are asked of support, not of the console.
pub fn usage(usage: &UsageRight, checked_at: Option<&str>, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.account;
    let colors = cx.theme().colors;
    let (shape, tone, title) = look(usage, strings);

    let gesture: Option<AnyElement> = match usage {
        UsageRight::Suspended { .. } | UsageRight::Unlicensed { .. } => Some(
            Button::new("account-usage-support", words.usage_contact_support)
                .icon(IconName::Mail)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Inverse)
                .on_click(|_, _, cx| contact_support(cx))
                .into_any_element(),
        ),
        UsageRight::Stale { console_url, .. } | UsageRight::Absent { console_url } => {
            let console = console_url.clone();

            Some(
                Button::new("account-usage-console", words.usage_open_console)
                    .icon(IconName::ExternalLink)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Inverse)
                    .on_click(move |_, _, cx| cx.open_url(&console))
                    .into_any_element(),
            )
        }
        UsageRight::Granted { .. } => None,
    };

    let valid_until = match usage {
        UsageRight::Granted {
            valid_until: Some(until),
            ..
        } => Some(fill(
            words.usage_valid_until,
            &[("date", &day(locale(cx), until))],
        )),
        _ => None,
    };

    Panel::new()
        .child(
            div()
                .flex()
                .items_start()
                .gap_3()
                .child(div().pt_1().child(StatusDot::new(shape, tone).size(12.)))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(div().text_color(colors.ink).child(title))
                        .child(
                            div()
                                .mt_1()
                                .text_small()
                                .text_color(colors.ink_3)
                                .child(detail(usage, checked_at, cx)),
                        )
                        .when(matches!(usage, UsageRight::Stale { .. }), |column| {
                            column.child(
                                div()
                                    .mt_1()
                                    .text_small()
                                    .text_color(colors.ink_2)
                                    .child(words.usage_stale_fix),
                            )
                        })
                        .when_some(valid_until, |column, until| {
                            column.child(
                                div()
                                    .mt(u(6.))
                                    .font_data()
                                    .text_small()
                                    .text_color(colors.ink_3)
                                    .child(until),
                            )
                        }),
                )
                .children(gesture.map(|gesture| div().flex_none().self_center().child(gesture))),
        )
        .into_any_element()
}
