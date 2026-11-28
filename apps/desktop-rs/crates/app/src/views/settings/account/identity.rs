use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, div, relative};
use platform::AccountState;
use ui::{
    ActiveTheme, Button, ButtonSize, ConfirmButton, Fact, FactList, IconName, Panel, Section,
    TypeExt,
};

use crate::i18n::t;
use crate::stores::account::AccountArea;

/// Electron's `AccountIdentityCard`: who is signed in, for which organization, and the way out.
pub fn identity(state: &AccountState, area: &Entity<AccountArea>, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.account;
    let colors = cx.theme().colors;

    let Some(identity) = state.view.identity.as_ref() else {
        return div().into_any_element();
    };

    let (refresher, leaver) = (area.clone(), area.clone());
    let actions = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            Button::new("account-refresh", words.identity_refresh)
                .icon(IconName::RotateCw)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| refresher.update(cx, |area, cx| area.refresh(cx))),
        )
        .child(
            ConfirmButton::new(
                "account-sign-out",
                words.identity_disconnect,
                words.identity_disconnect_question,
                words.identity_disconnect,
                strings.common.cancel,
            )
            .icon(IconName::LogOut)
            .on_confirm(move |_, cx| leaver.update(cx, |area, cx| area.sign_out(cx))),
        );

    let organization = identity
        .organization
        .as_ref()
        .map_or(words.identity_no_organization.to_owned(), |held| {
            held.name.clone()
        });
    let mut organization = Fact::new(words.identity_organization, organization).prose();

    if let Some(role) = identity.role.as_deref() {
        organization = organization.detail(strings.roles.named(role).to_owned());
    }

    let unsealed = (!state.sealed).then(|| {
        div()
            .border_t_1()
            .border_color(colors.line)
            .pt_3()
            .text_small()
            .line_height(relative(1.625))
            .text_color(colors.warn)
            .child(words.identity_unsealed)
    });

    Section::new(words.identity_title)
        .action(actions)
        .child(
            Panel::new().child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        FactList::new()
                            .child(
                                Fact::new(words.identity_name, identity.name.clone())
                                    .detail(identity.email.clone())
                                    .prose(),
                            )
                            .child(organization),
                    )
                    .children(unsealed),
            ),
        )
        .into_any_element()
}
