//! Electron's `AccountPanel`: the sign-in, or who is signed in, and this account's devices.

mod approvals;
mod devices;
mod gate;
mod identity;
mod license;
pub(crate) mod sign_in;
mod usage;

use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div,
};
use ui::scale::u;
use ui::tokens::SPACE_GUTTER;
use ui::{Section, SkeletonCards, WaitingLine};

use crate::i18n::t;
use crate::stores::account::approvals::Approvals;
use crate::stores::account::{AccountArea, Devices};
use crate::views::settings::account::approvals::approvals;
use crate::views::settings::account::devices::devices;
use crate::views::settings::account::identity::identity;
use crate::views::settings::account::license::license;
use crate::views::settings::account::sign_in::sign_in;
use crate::views::settings::account::usage::usage;

pub use gate::gate;

pub struct AccountPanel {
    area: Entity<AccountArea>,
    approvals: Entity<Approvals>,
}

impl AccountPanel {
    fn new(cx: &mut Context<Self>) -> Self {
        let area = AccountArea::get(cx);
        let approvals = Approvals::get(cx);

        cx.observe(&area, |panel, area, cx| {
            panel.list_once_signed_in(&area, cx);
            cx.notify();
        })
        .detach();
        cx.observe(&approvals, |_, _, cx| cx.notify()).detach();
        area.update(cx, |area, cx| area.read(cx));

        Self { area, approvals }
    }

    /// The devices and the approvals are read once a session exists, not before: signed out there is nothing to ask.
    fn list_once_signed_in(&self, area: &Entity<AccountArea>, cx: &mut Context<Self>) {
        let held = area.read(cx);
        let signed_in = held
            .state
            .as_ref()
            .is_some_and(|state| state.view.identity.is_some());

        if signed_in && held.devices == Devices::Idle {
            area.update(cx, |area, cx| area.read_devices(cx));
            self.approvals
                .update(cx, |approvals, cx| approvals.read(cx));
        }
    }
}

impl Render for AccountPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let held = self.area.read(cx);

        let Some(state) = held.state.clone() else {
            let title = t(cx).account.reading_title;

            return div()
                .flex()
                .flex_col()
                .gap(u(SPACE_GUTTER))
                .child(WaitingLine::new("account-reading", title))
                .child(SkeletonCards::new("account-skeleton", title, 2))
                .into_any_element();
        };

        let held_identity = state.view.identity.as_ref();
        let licence = held_identity.and_then(|identity| {
            identity
                .servers
                .as_ref()
                .map(|servers| license(servers, identity.license_grant.as_ref(), cx))
        });
        let mut body: Vec<AnyElement> = vec![
            Section::new(t(cx).account.usage_title)
                .child(usage(&state.usage, state.view.checked_at.as_deref(), cx))
                .children(licence)
                .into_any_element(),
        ];

        if held_identity.is_some() {
            body.push(identity(&state, &self.area, cx));
            body.extend(approvals(&self.approvals, cx));
            body.push(devices(state.view.device.as_ref(), &self.area, cx));
        } else {
            body.push(sign_in(&state.console_url, &self.area, cx));
        }

        div()
            .flex()
            .flex_col()
            .gap_8()
            .children(body)
            .into_any_element()
    }
}

pub fn panel(window: &mut Window, cx: &mut App) -> AnyElement {
    window
        .use_keyed_state("settings-account", cx, |_, cx| AccountPanel::new(cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::i18n::Locale;
    use crate::stores::account::SignIn;
    use crate::stores::navigation::{Navigation, SettingsSection, View};
    use crate::testing::{settle, shell_window};

    #[gpui::test]
    fn a_computer_with_no_session_opens_on_the_sign_in_and_reads_no_devices(
        cx: &mut TestAppContext,
    ) {
        let window = shell_window(Locale::En, cx);

        window.update(|_, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| {
                navigation.go_to(View::Settings, cx);
                navigation.set_settings_section(SettingsSection::Account, cx);
            });
        });
        settle(&window.executor());
        window.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        settle(&window.executor());

        window.update(|_, cx| {
            let area = AccountArea::get(cx);
            let held = area.read(cx);

            assert!(
                held.state
                    .as_ref()
                    .is_some_and(|state| state.view.identity.is_none())
            );
            assert_eq!(held.sign_in, SignIn::Idle);
            assert_eq!(held.devices, Devices::Idle);
        });
    }
}
