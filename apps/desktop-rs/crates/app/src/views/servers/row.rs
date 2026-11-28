use data::servers::Server;
use data::ssh_config::Origin;
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use platform::ServerGrant;
use ui::scale::u;
use ui::tokens::RADIUS_SM;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, CopyField, Dialog, Fact,
    FactList, IconButton, IconName, Panel, StatusDot, StatusShape, Tone, with_tooltip,
};

use super::panel::ServersPanel;
use super::sudo_fact::sudo_fact;
use crate::i18n::{Strings, fill, t};
use crate::views::fleet::{Fleet, Removal, grant_detail, grant_open};
use crate::views::scaffold::account_said;

fn live_grant(server: &Server) -> Option<ServerGrant> {
    ServerGrant::read(server).filter(|grant| !grant.gone())
}

pub fn config_label(server: &Server, strings: &Strings) -> &'static str {
    let words = &strings.servers;

    if ServerGrant::read(server).is_some_and(|grant| grant.adopted) {
        words.row_config_granted
    } else if server.origin == Origin::App {
        words.row_config_app
    } else {
        words.row_config_system
    }
}

/// Only the platform deletes a granted machine: removing it here only hides it.
fn confirm_words(server: &Server, strings: &Strings) -> (&'static str, &'static str) {
    let words = &strings.servers;

    if live_grant(server).is_some() {
        (
            words.row_confirm_granted_or_forget,
            words.row_confirm_remove_granted,
        )
    } else if server.origin == Origin::App {
        (words.row_confirm_app, words.row_confirm_remove)
    } else {
        (words.row_confirm_system, words.row_confirm_remove)
    }
}

impl ServersPanel {
    pub(super) fn row(
        &self,
        server: &Server,
        active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let strings = t(cx);
        let words = &strings.servers;
        let colors = cx.theme().colors;
        let panel = cx.entity().downgrade();
        let id = server.id.clone();
        let editing = self
            .editing
            .as_ref()
            .filter(|(open, _)| open == &server.id)
            .map(|(_, edit)| edit.clone());
        let revealed = self.area.read(cx).revealed.get(&server.id).cloned();
        let confirming = self.confirming.as_deref() == Some(server.id.as_str());

        let activate = {
            let panel = panel.clone();
            let id = id.clone();
            let label = fill(words.row_activate, &[("name", &server.name)]);
            let trigger: gpui::ElementId = format!("servers-activate-{id}").into();

            with_tooltip(
                div()
                    .id(trigger.clone())
                    .size(u(28.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded(u(RADIUS_SM))
                    .cursor_pointer()
                    .hover(|style| style.bg(colors.raised))
                    .on_click(move |_, _, cx| {
                        panel
                            .update(cx, |panel, cx| {
                                panel.area.update(cx, |area, cx| area.activate(&id, cx));
                            })
                            .ok();
                    })
                    .child(
                        StatusDot::new(
                            if active {
                                StatusShape::Filled
                            } else {
                                StatusShape::Empty
                            },
                            Tone::Neutral,
                        )
                        .size(13.),
                    ),
                &trigger,
                label.into(),
                window,
                cx,
            )
        };

        let edit_button = {
            let panel = panel.clone();
            let id = id.clone();

            IconButton::new(
                format!("servers-edit-{id}"),
                IconName::Pencil,
                fill(words.row_edit, &[("name", &server.name)]),
            )
            .variant(ButtonVariant::Discreet)
            .toggled(editing.is_some())
            .on_click(move |_, window, cx| {
                panel
                    .update(cx, |panel, cx| panel.toggle_edit(&id, window, cx))
                    .ok();
            })
        };

        let key_button = (server.origin == Origin::App
            && !ServerGrant::read(server).is_some_and(|grant| grant.adopted))
        .then(|| {
            let panel = panel.clone();
            let id = id.clone();

            IconButton::new(
                format!("servers-key-{id}"),
                IconName::KeyRound,
                if revealed.is_some() {
                    words.row_hide_public_key
                } else {
                    words.row_show_public_key
                },
            )
            .variant(ButtonVariant::Discreet)
            .on_click(move |_, _, cx| {
                panel
                    .update(cx, |panel, cx| {
                        panel
                            .area
                            .update(cx, |area, cx| area.toggle_public_key(&id, cx));
                    })
                    .ok();
            })
        });

        let remove_button = {
            let panel = panel.clone();
            let id = id.clone();

            IconButton::new(
                format!("servers-remove-{id}"),
                IconName::Trash2,
                fill(words.row_remove, &[("name", &server.name)]),
            )
            .variant(ButtonVariant::Danger)
            .on_click(move |_, _, cx| {
                panel
                    .update(cx, |panel, cx| {
                        panel.confirming = Some(id.clone());
                        cx.notify();
                    })
                    .ok();
            })
        };

        let address = if server.origin == Origin::System {
            server.host.clone()
        } else {
            format!("{}@{}:{}", server.user, server.host, server.port)
        };

        let mut facts = FactList::new()
            .columns(3)
            .child(Fact::token(
                ElementId::Name(format!("server-address-{}", server.id).into()),
                words.field_address,
                address,
            ))
            .child(Fact::new(
                words.row_config_label,
                config_label(server, strings),
            ))
            .child(Fact::token(
                ElementId::Name(format!("server-host-key-{}", server.id).into()),
                words.row_host_key_label,
                server
                    .host_fingerprint
                    .clone()
                    .unwrap_or_else(|| words.row_not_pinned.to_owned()),
            ));

        let grant = live_grant(server);

        if let Some(grant) = &grant {
            facts = facts.children(grant_detail(grant, cx));
        }

        if server.origin == Origin::App {
            facts = facts.wide(sudo_fact(&server.id, window, cx));
        }

        let opening = grant
            .as_ref()
            .and_then(|grant| grant_open(&server.id, grant, cx));
        let dialog = self.confirm_dialog(server, grant.is_some(), confirming, cx);
        let entry = crate::views::onboarding::entry(&server.id, cx);

        Panel::new()
            .when(active, |panel| panel.border_color(colors.line_strong))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(activate)
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(colors.ink)
                            .child(server.name.clone()),
                    )
                    .child(edit_button)
                    .children(key_button)
                    .child(remove_button),
            )
            .child(div().mt_4().pl(u(28.)).child(facts))
            .children(opening)
            .children(editing.map(|edit| div().mt(u(20.)).child(edit)))
            .children(revealed.map(|key| {
                div().mt(u(20.)).pl(u(28.)).child(CopyField::new(
                    format!("servers-public-key-{id}"),
                    words.field_public_key,
                    key,
                    fill(strings.common.copy, &[("label", words.field_public_key)]),
                    strings.common.copied,
                ))
            }))
            .children(entry)
            .child(dialog)
            .into_any_element()
    }

    /// A granted server is only hidden here; "delete everywhere" erases it on the platform first.
    fn confirm_dialog(
        &self,
        server: &Server,
        granted: bool,
        confirming: bool,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let strings = t(cx);
        let words = &strings.servers;
        let colors = cx.theme().colors;
        let panel = cx.entity().downgrade();
        let fleet = Fleet::get(cx);
        let id = server.id.clone();
        let (question, remove_label) = confirm_words(server, strings);
        let removal = fleet.read(cx).removal.clone();
        let forgetting = removal == Removal::Working(id.clone());
        let refusal = match &removal {
            Removal::Refused { server_id, error } if *server_id == id => {
                Some(account_said(strings, error))
            }
            _ => None,
        };

        let close = {
            let panel = panel.clone();
            let fleet = fleet.clone();

            move |cx: &mut gpui::App| {
                if forgetting {
                    return;
                }

                fleet.update(cx, |fleet, cx| fleet.forget_removal(cx));
                panel
                    .update(cx, |panel, cx| {
                        panel.confirming = None;
                        cx.notify();
                    })
                    .ok();
            }
        };
        let cancel = close.clone();
        let remove = {
            let panel = panel.clone();
            let id = id.clone();

            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                panel
                    .update(cx, |panel, cx| {
                        panel.confirming = None;
                        panel.area.update(cx, |area, cx| area.remove(&id, cx));
                    })
                    .ok();
            }
        };

        let mut dialog = Dialog::new(
            format!("servers-confirm-{id}"),
            fill(words.row_confirm_question, &[("name", &server.name)]),
            confirming,
        )
        .on_close(move |_, cx| close(cx))
        .action(
            Button::new(
                format!("servers-confirm-{id}-cancel"),
                strings.common.cancel,
            )
            .variant(ButtonVariant::Discreet)
            .size(ButtonSize::Sm)
            .disabled(forgetting)
            .on_click(move |_, _, cx| cancel(cx)),
        );

        if granted {
            let forget = id.clone();

            dialog = dialog.action(
                Button::new(
                    format!("servers-confirm-{id}-forget"),
                    words.row_confirm_forget,
                )
                .icon(IconName::Trash2)
                .variant(ButtonVariant::Destructive)
                .size(ButtonSize::Sm)
                .loading(forgetting)
                .on_click(move |_, _, cx| {
                    fleet.update(cx, |fleet, cx| fleet.forget(&forget, cx));
                }),
            );
        }

        dialog
            .action(
                Button::new(format!("servers-confirm-{id}-remove"), remove_label)
                    .icon(IconName::Trash2)
                    .variant(ButtonVariant::Destructive)
                    .size(ButtonSize::Sm)
                    .disabled(forgetting)
                    .on_click(remove),
            )
            .child(
                div()
                    .text_color(colors.ink_2)
                    .line_height(gpui::relative(1.625))
                    .child(question),
            )
            .children(refusal.map(|(message, fix)| {
                div()
                    .mt_3()
                    .child(Callout::new(CalloutTone::Danger, message).fix(fix))
            }))
    }
}
