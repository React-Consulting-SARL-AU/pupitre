use gpui::{AnyElement, App, FontWeight, IntoElement, ParentElement, Styled, div, relative};
use platform::AccountIdentity;
use ui::scale::u;
use ui::{ActiveTheme, Field, Icon, IconName, Panel, Select, TypeExt};

use crate::i18n::{fill, t};
use crate::stores::account::AccountArea;

/// The console enrols the server under whichever organization is active when the agent is sent.
pub fn organization_note(identity: &AccountIdentity, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.onboarding;
    let colors = cx.theme().colors;
    let organization = identity.organization.as_ref();

    let title = organization.map_or_else(
        || words.organization_none.to_owned(),
        |organization| {
            fill(
                words.organization_title,
                &[("organization", &organization.name)],
            )
        },
    );
    let role = organization.and(identity.role.as_deref()).map(|role| {
        div()
            .mt_1()
            .text_small()
            .text_color(colors.ink_3)
            .child(fill(
                words.organization_role,
                &[("role", strings.roles.named(role))],
            ))
    });
    let none = organization.is_none().then(|| {
        div()
            .mt_1()
            .line_height(relative(1.625))
            .text_color(colors.ink_3)
            .child(words.organization_none_detail)
    });

    let switch = (identity.organizations.len() > 1).then(|| {
        let select = identity.organizations.iter().fold(
            Select::new(
                "onboarding-organization",
                words.organization_switch_label,
                organization
                    .map(|organization| organization.id.clone())
                    .unwrap_or_default(),
            )
            .placeholder("—"),
            |select, membership| {
                select.option(
                    membership.id.clone(),
                    format!(
                        "{} · {}",
                        membership.name,
                        strings.roles.named(&membership.role)
                    ),
                )
            },
        );

        Field::new(
            words.organization_switch_label,
            select.on_change(|picked, _, cx| {
                let picked = picked.to_string();

                AccountArea::get(cx)
                    .update(cx, |account, cx| account.switch_organization(&picked, cx));
            }),
        )
    });

    Panel::new()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .mt(u(2.))
                                .child(Icon::new(IconName::Users, colors.ink_3).size(15.)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.ink)
                                        .child(title),
                                )
                                .children(none)
                                .children(role),
                        ),
                )
                .children(switch),
        )
        .into_any_element()
}
