use contract::FREE_SERVERS;
use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, div};
use platform::{LicenseGrant, MeServers, SUPPORT_CONTACT};
use ui::{
    ActiveTheme, Button, ButtonSize, Fact, FactList, IconName, Panel, StatusDot, StatusShape, Tone,
};

use crate::format::day;
use crate::i18n::{Strings, fill, locale, t};
use crate::runtime::contact_support;

/// A status Stripe adds later falls back to its own name.
fn look(status: &str, strings: &Strings) -> (StatusShape, Tone, String) {
    let words = &strings.account;
    let (shape, tone, title) = match status {
        "active" => (StatusShape::Filled, Tone::Ok, words.license_status_active),
        "canceled" => (
            StatusShape::Struck,
            Tone::Neutral,
            words.license_status_canceled,
        ),
        "incomplete" => (
            StatusShape::Empty,
            Tone::Warn,
            words.license_status_incomplete,
        ),
        "past_due" => (
            StatusShape::Empty,
            Tone::Warn,
            words.license_status_past_due,
        ),
        "paused" => (StatusShape::Empty, Tone::Warn, words.license_status_paused),
        "unpaid" => (
            StatusShape::Struck,
            Tone::Danger,
            words.license_status_unpaid,
        ),
        other => (StatusShape::Empty, Tone::Neutral, other),
    };

    (shape, tone, title.to_owned())
}

/// Electron's `AccountLicenseCard`: the organization's servers against its limit, and what its licence adds.
pub fn license(servers: &MeServers, grant: Option<&LicenseGrant>, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.account;
    let colors = cx.theme().colors;
    let full = servers.used >= servers.limit;

    let status = grant.map(|grant| {
        let (shape, tone, title) = look(&grant.status, strings);

        div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().pt_1().child(StatusDot::new(shape, tone).size(12.)))
            .child(div().text_color(colors.ink).child(title))
    });

    let mut facts = FactList::new().child(
        Fact::new(
            words.license_servers,
            fill(
                words.license_servers_of,
                &[
                    ("used", &servers.used.to_string()),
                    ("limit", &servers.limit.to_string()),
                ],
            ),
        )
        .detail(fill(
            words.license_free_tier,
            &[
                ("free", &FREE_SERVERS.to_string()),
                ("support", SUPPORT_CONTACT),
            ],
        )),
    );

    if let Some(grant) = grant.filter(|grant| grant.seats > 0) {
        facts = facts.child(Fact::new(
            words.usage_title,
            locale(cx).plural(words.license_seats, grant.seats as usize),
        ));
    }

    if let Some(end) = grant.and_then(|grant| grant.current_period_end.as_deref()) {
        facts = facts.child(Fact::new(words.license_ends_on, day(locale(cx), end)));
    }

    let support = full.then(|| {
        Button::new("account-license-support", words.usage_contact_support)
            .icon(IconName::Mail)
            .size(ButtonSize::Sm)
            .on_click(|_, _, cx| contact_support(cx))
    });

    Panel::new()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .children(status)
                .child(facts)
                .children(support.map(|button| div().child(button))),
        )
        .into_any_element()
}
