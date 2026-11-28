use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription, Window,
    div, relative,
};
use platform::AccountIdentity;
use ui::scale::u;
use ui::tokens::SPACE_SECTION;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, ErrorNotice, IconName, Panel, Section,
    StatusDot, StatusShape, Tone, TypeExt,
};

use super::store::{Fleet, FleetState, granted_servers};
use crate::i18n::{locale, t};
use crate::stores::account::AccountArea;
use crate::views::scaffold::account_said;
use crate::views::servers::ServersArea;

/// Electron's `FleetPanel`: the organizations to switch between, then what the grants say that the rows cannot.
pub struct FleetPanel {
    fleet: Entity<Fleet>,
    account: Entity<AccountArea>,
    area: Entity<ServersArea>,
    /// The organization the last read was for: the heartbeat that follows the platform lives above the screens.
    read_for: Option<Option<String>>,
    /// In the onboarding, "nothing granted" would stand in the way of adding a machine.
    silent_when_empty: bool,
    _watched: Vec<Subscription>,
}

impl FleetPanel {
    pub fn new(silent_when_empty: bool, cx: &mut Context<Self>) -> Self {
        let fleet = Fleet::get(cx);
        let account = AccountArea::get(cx);
        let area = ServersArea::get(cx);
        let watched = vec![
            cx.observe(&fleet, |_, _, cx| cx.notify()),
            cx.observe(&area, |_, _, cx| cx.notify()),
            cx.observe(&account, |panel, _, cx| panel.first_read(cx)),
        ];

        let mut panel = Self {
            fleet,
            account,
            area,
            read_for: None,
            silent_when_empty,
            _watched: watched,
        };

        panel.first_read(cx);
        panel
    }

    fn identity(&self, cx: &Context<Self>) -> Option<AccountIdentity> {
        self.account
            .read(cx)
            .state
            .as_ref()
            .and_then(|state| state.view.identity.clone())
    }

    /// Read once an identity is there, and again when another organization becomes the active one.
    fn first_read(&mut self, cx: &mut Context<Self>) {
        let organization = self
            .identity(cx)
            .map(|identity| identity.organization.map(|organization| organization.id));

        let Some(organization) = organization else {
            cx.notify();
            return;
        };

        if self.read_for.as_ref() == Some(&organization) {
            cx.notify();
            return;
        }

        self.read_for = Some(organization);
        self.fleet.update(cx, |fleet, cx| fleet.read(cx));
    }

    fn organizations(&self, identity: &AccountIdentity, cx: &Context<Self>) -> AnyElement {
        let strings = t(cx);
        let words = &strings.fleet;
        let colors = cx.theme().colors;
        let active = identity
            .organization
            .as_ref()
            .map(|organization| organization.id.clone());

        let rows = identity.organizations.iter().map(|organization| {
            let current = active.as_deref() == Some(organization.id.as_str());
            let account = self.account.clone();
            let id = organization.id.clone();

            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    StatusDot::new(
                        if current {
                            StatusShape::Filled
                        } else {
                            StatusShape::Empty
                        },
                        Tone::Neutral,
                    )
                    .size(10.),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.ink_2)
                        .child(organization.name.clone()),
                )
                .child(
                    div()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(strings.roles.named(&organization.role).to_owned()),
                )
                .child(if current {
                    div()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(words.organizations_active)
                        .into_any_element()
                } else {
                    Button::new(
                        format!("fleet-switch-{}", organization.id),
                        words.organizations_switch,
                    )
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Discreet)
                    .on_click(move |_, _, cx| {
                        account.update(cx, |account, cx| account.switch_organization(&id, cx));
                    })
                    .into_any_element()
                })
        });

        Section::new(words.organizations_heading)
            .child(Panel::new().child(div().flex().flex_col().gap_2().children(rows)))
            .into_any_element()
    }

    fn note(text: String, cx: &Context<Self>) -> gpui::Div {
        div()
            .text_small()
            .line_height(relative(1.625))
            .text_color(cx.theme().colors.ink_3)
            .child(text)
    }
}

impl Render for FleetPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(identity) = self.identity(cx) else {
            return div().into_any_element();
        };

        let strings = t(cx);
        let words = &strings.fleet;
        let fleet = self.fleet.read(cx);
        let config = &self.area.read(cx).config;
        let servers = granted_servers(config).len();
        let unreachable = fleet.unreachable();
        let dismissed = fleet.dismissed(config);
        let several = identity.organizations.len() > 1;
        let failed = match &fleet.state {
            FleetState::Failed(error) => Some(account_said(strings, error)),
            _ => None,
        };
        let nothing_granted = matches!(fleet.state, FleetState::Read(_))
            && servers == 0
            && dismissed == 0
            && unreachable == 0
            && !self.silent_when_empty
            && identity.role.as_deref() != Some("owner");
        let notes = failed.is_some() || nothing_granted || dismissed > 0 || unreachable > 0;

        if !(several || notes) {
            return div().into_any_element();
        }

        let mut grants = Section::new(words.grants_title);

        if let Some((message, fix)) = failed {
            let again = self.fleet.clone();

            grants = grants.child(ErrorNotice::new("fleet-failed", message).fix(fix).retry(
                strings.common.retry,
                move |_, cx| {
                    again.update(cx, |fleet, cx| fleet.read(cx));
                },
            ));
        }

        if nothing_granted {
            grants = grants.child(Self::note(words.empty_detail.to_owned(), cx));
        }

        if dismissed > 0 {
            let restore = self.fleet.clone();

            grants = grants.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(Self::note(
                        locale(cx).plural(words.dismissed, dismissed),
                        cx,
                    ))
                    .child(
                        Button::new("fleet-restore", words.restore)
                            .icon(IconName::Undo2)
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Discreet)
                            .on_click(move |_, _, cx| {
                                restore.update(cx, |fleet, cx| fleet.restore(cx));
                            }),
                    ),
            );
        }

        if unreachable > 0 {
            grants = grants.child(Self::note(
                locale(cx).plural(words.no_address, unreachable),
                cx,
            ));
        }

        div()
            .flex()
            .flex_col()
            .gap(u(SPACE_SECTION))
            .children(several.then(|| self.organizations(&identity, cx)))
            .children(notes.then_some(grants))
            .into_any_element()
    }
}
