use contract::FREE_SERVERS;
use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, div};
use platform::{AccountIdentity, AccountState, SUPPORT_CONTACT, UsageRight};
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, ConfirmButton, GateScreen, IconName, Inset,
    Panel, TypeExt, WaitingLine,
};

use crate::i18n::{Strings, fill, t};
use crate::runtime::contact_support;
use crate::stores::account::{AccountArea, Gate};
use crate::stores::navigation::{Navigation, SettingsSection};
use crate::views::settings::account::sign_in::sign_in;
use crate::views::settings::account::usage::usage;

/// Electron's `AccountGateLicenseCard`: only support lifts a suspension or grants a licence; then a refresh reads it.
fn blocked_card(identity: &AccountIdentity, area: &Entity<AccountArea>, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.account;
    let colors = cx.theme().colors;
    let (refresher, leaver) = (area.clone(), area.clone());

    Panel::new()
        .inset(Inset::Lg)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    Button::new("gate-support", words.usage_contact_support)
                        .icon(IconName::Mail)
                        .variant(ButtonVariant::Inverse)
                        .on_click(|_, _, cx| contact_support(cx)),
                )
                .child(
                    Button::new("gate-refresh", words.identity_refresh)
                        .icon(IconName::RotateCw)
                        .variant(ButtonVariant::Discreet)
                        .on_click(move |_, _, cx| {
                            refresher.update(cx, |area, cx| area.refresh(cx));
                        }),
                ),
        )
        .child(
            div()
                .mt_4()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .border_t_1()
                .border_color(colors.line)
                .pt_4()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(fill(words.gate_signed_in_as, &[("email", &identity.email)])),
                )
                .child(
                    ConfirmButton::new(
                        "gate-sign-out",
                        words.identity_disconnect,
                        words.identity_disconnect_question,
                        words.identity_disconnect,
                        strings.common.cancel,
                    )
                    .icon(IconName::LogOut)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Discreet)
                    .on_confirm(move |_, cx| leaver.update(cx, |area, cx| area.sign_out(cx))),
                ),
        )
        .into_any_element()
}

/// Suspended, or past the free servers without a licence: the reason, worded with the organization's numbers.
fn blocked(state: &AccountState, strings: &Strings) -> Option<(&'static str, String)> {
    let words = &strings.account;
    let identity = state.view.identity.as_ref()?;
    let organization = identity
        .organization
        .as_ref()
        .map_or(words.identity_no_organization, |held| held.name.as_str());
    let free = FREE_SERVERS.to_string();
    let worded = |text: &str, used: &str| {
        fill(
            text,
            &[
                ("org", organization),
                ("used", used),
                ("free", &free),
                ("support", SUPPORT_CONTACT),
            ],
        )
    };

    match &state.usage {
        UsageRight::Unlicensed { servers, .. } => Some((
            words.gate_unlicensed_title,
            worded(words.gate_unlicensed_body, &servers.used.to_string()),
        )),
        UsageRight::Suspended { .. } => Some((
            words.gate_suspended_title,
            worded(words.gate_suspended_body, "0"),
        )),
        _ => None,
    }
}

/// Electron's `AccountGateScreen`: sign in, or the licence the organization is missing; the settings stay open.
/// `None` once the gate is open.
pub fn gate(cx: &mut App) -> Option<AnyElement> {
    let area = AccountArea::get(cx);
    let held = area.read(cx);
    let strings = t(cx);
    let words = &strings.account;

    let state = match held.gate() {
        Gate::Open => return None,
        Gate::Reading => {
            return Some(
                GateScreen::new("account-gate", words.gate_eyebrow, words.reading_title)
                    .narrow()
                    .child(WaitingLine::new(
                        "account-gate-reading",
                        words.reading_title,
                    ))
                    .into_any_element(),
            );
        }
        Gate::Closed => held.state.clone()?,
    };

    let settings = Button::new("gate-settings", words.gate_settings)
        .icon(IconName::Settings)
        .variant(ButtonVariant::Discreet)
        .on_click(|_, _, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| {
                navigation.open_settings(SettingsSection::Account, cx);
            });
        });

    if let (Some((title, lead)), Some(identity)) =
        (blocked(&state, strings), state.view.identity.as_ref())
    {
        return Some(
            GateScreen::new("account-gate", words.gate_eyebrow, title)
                .narrow()
                .lead(lead)
                .action(settings)
                .child(blocked_card(identity, &area, cx))
                .into_any_element(),
        );
    }

    let mut screen = GateScreen::new("account-gate", words.gate_eyebrow, words.gate_title)
        .narrow()
        .lead(words.gate_body)
        .action(settings)
        .child(sign_in(&state.console_url, &area, cx));

    if held.skippable() {
        let bypasser = area.clone();

        screen = screen.action(
            Button::new("gate-skip", words.gate_development_skip)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Discreet)
                .on_click(move |_, _, cx| bypasser.update(cx, |area, cx| area.bypass(cx))),
        );
    }

    // No account yet is this screen's nominal state, not a fault to report.
    if !matches!(state.usage, UsageRight::Absent { .. }) {
        screen = screen.child(usage(&state.usage, state.view.checked_at.as_deref(), cx));
    }

    Some(screen.into_any_element())
}
