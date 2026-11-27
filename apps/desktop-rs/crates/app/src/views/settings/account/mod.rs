//! Electron's `AccountPanel`: the sign-in, or who is signed in, and this account's devices.

mod devices;
mod identity;
mod sign_in;

use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div,
};
use ui::WaitingLine;

use crate::i18n::t;
use crate::stores::account::{AccountArea, Devices};
use crate::views::settings::account::devices::devices;
use crate::views::settings::account::identity::identity;
use crate::views::settings::account::sign_in::sign_in;

pub struct AccountPanel {
    area: Entity<AccountArea>,
}

impl AccountPanel {
    fn new(cx: &mut Context<Self>) -> Self {
        let area = AccountArea::get(cx);

        cx.observe(&area, |panel, area, cx| {
            panel.list_once_signed_in(&area, cx);
            cx.notify();
        })
        .detach();
        area.update(cx, |area, cx| area.read(cx));

        Self { area }
    }

    /// The devices are read once a session exists, not before: signed out there is no list to ask for.
    fn list_once_signed_in(&self, area: &Entity<AccountArea>, cx: &mut Context<Self>) {
        let held = area.read(cx);
        let signed_in = held
            .state
            .as_ref()
            .is_some_and(|state| state.view.identity.is_some());

        if signed_in && held.devices == Devices::Idle {
            area.update(cx, |area, cx| area.read_devices(cx));
        }
    }
}

impl Render for AccountPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let held = self.area.read(cx);

        let Some(state) = held.state.clone() else {
            return WaitingLine::new("account-reading", t(cx).account.reading_title)
                .into_any_element();
        };

        let body: Vec<AnyElement> = if state.view.identity.is_some() {
            vec![
                identity(&state, &self.area, cx),
                devices(state.view.device.as_ref(), &self.area, cx),
            ]
        } else {
            vec![sign_in(&state.console_url, &self.area, cx)]
        };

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
