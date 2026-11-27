use contract::schema::ServiceStopResultLogin;
use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, div};
use ui::{ActiveTheme, Callout, CalloutTone, Section, StatePill, TypeExt};

use crate::i18n::t;
use crate::looks::login_look;

/// Electron's `ServiceAccount`: who the service is signed in as, and the agent's fix when it is not.
pub fn account(login: &ServiceStopResultLogin, cx: &App) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let (look, word) = login_look(login.state, strings);

    let status = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .child(StatePill::new("service-login", look.shape, look.tone, word))
        .children(login.account.clone().map(|account| {
            div()
                .min_w_0()
                .font_data()
                .text_control()
                .text_color(colors.ink)
                .child(account)
        }));

    Section::new(strings.services.account_title)
        .child(status)
        .children(
            login
                .fix
                .clone()
                .map(|fix| Callout::new(CalloutTone::Warn, fix)),
        )
        .into_any_element()
}
