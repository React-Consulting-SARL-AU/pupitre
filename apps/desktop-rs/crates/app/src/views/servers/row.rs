use data::servers::Server;
use data::ssh_config::Origin;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use serde_json::Value;
use ui::tokens::RADIUS_SM;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, CopyField, Dialog, Fact, FactList, IconButton,
    IconName, Panel, StatusDot, StatusShape, Tone, TypeExt, with_tooltip,
};

use super::panel::ServersPanel;
use crate::i18n::{Strings, fill, t};

/// The platform's word for a granted server, as the file keeps it: the platform owns its shape.
pub(super) struct Grant {
    status: String,
    listed: bool,
    key_ready: bool,
    adopted: bool,
    organization: Option<String>,
}

impl Grant {
    pub(super) fn of(server: &Server) -> Option<Self> {
        let grant = server.grant.as_ref()?;
        let flag = |key: &str| grant.get(key).and_then(Value::as_bool).unwrap_or(false);

        Some(Self {
            status: grant
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            listed: flag("listed"),
            key_ready: flag("keyReady"),
            adopted: flag("adopted"),
            organization: grant
                .get("organization")
                .and_then(|organization| organization.get("name"))
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }

    /// A suspended server is not gone: a licence comes back, and the entry has to survive the wait.
    fn gone(&self) -> bool {
        !self.listed || self.status == "revoked"
    }

    fn withdrawn(&self) -> bool {
        self.gone() || self.status == "suspended"
    }

    fn pending(&self) -> bool {
        !self.withdrawn() && (!self.key_ready || self.status == "enrolling")
    }

    fn look(&self, strings: &Strings) -> (StatusShape, Tone, &'static str) {
        let words = &strings.fleet;

        if self.withdrawn() {
            (StatusShape::Struck, Tone::Danger, words.row_withdrawn)
        } else if self.pending() {
            (StatusShape::Breathing, Tone::Warn, words.row_pending)
        } else {
            (StatusShape::Filled, Tone::Ok, words.row_granted)
        }
    }

    fn status_label(&self, strings: &Strings) -> String {
        let words = &strings.fleet;

        match self.status.as_str() {
            "active" => words.status_active,
            "enrolling" => words.status_enrolling,
            "grace" => words.status_grace,
            "revoked" => words.status_revoked,
            "suspended" => words.status_suspended,
            other => other,
        }
        .to_owned()
    }
}

fn live_grant(server: &Server) -> Option<Grant> {
    Grant::of(server).filter(|grant| !grant.gone())
}

pub fn config_label(server: &Server, strings: &Strings) -> &'static str {
    let words = &strings.servers;

    if Grant::of(server).is_some_and(|grant| grant.adopted) {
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
                    .size(px(28.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded(px(RADIUS_SM))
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
            && !Grant::of(server).is_some_and(|grant| grant.adopted))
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
            .child(Fact::new(words.field_address, address))
            .child(Fact::new(
                words.row_config_label,
                config_label(server, strings),
            ))
            .child(Fact::new(
                words.row_host_key_label,
                server
                    .host_fingerprint
                    .clone()
                    .unwrap_or_else(|| words.row_not_pinned.to_owned()),
            ));

        if let Some(grant) = live_grant(server) {
            let (shape, tone, label) = grant.look(strings);

            facts = facts.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(ui::Label::new(strings.fleet.row_platform_state))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .font_data()
                            .text_small()
                            .text_color(colors.ink_2)
                            .child(StatusDot::new(shape, tone).size(9.))
                            .child(format!("{label} · {}", grant.status_label(strings))),
                    ),
            );

            if let Some(organization) = grant.organization {
                facts = facts.child(Fact::new(strings.fleet.row_organization, organization));
            }
        }

        let (question, remove_label) = confirm_words(server, strings);
        let dialog = {
            let cancel = panel.clone();
            let close = panel.clone();
            let confirm = panel.clone();
            let id = id.clone();

            Dialog::new(
                format!("servers-confirm-{id}"),
                fill(words.row_confirm_question, &[("name", &server.name)]),
                confirming,
            )
            .on_close(move |_, cx| {
                close
                    .update(cx, |panel, cx| {
                        panel.confirming = None;
                        cx.notify();
                    })
                    .ok();
            })
            .action(
                Button::new(
                    format!("servers-confirm-{id}-cancel"),
                    strings.common.cancel,
                )
                .variant(ButtonVariant::Discreet)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| {
                    cancel
                        .update(cx, |panel, cx| {
                            panel.confirming = None;
                            cx.notify();
                        })
                        .ok();
                }),
            )
            .action(
                Button::new(format!("servers-confirm-{id}-remove"), remove_label)
                    .icon(IconName::Trash2)
                    .variant(ButtonVariant::Destructive)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| {
                        confirm
                            .update(cx, |panel, cx| {
                                panel.confirming = None;
                                panel.area.update(cx, |area, cx| area.remove(&id, cx));
                            })
                            .ok();
                    }),
            )
            .child(
                div()
                    .text_color(colors.ink_2)
                    .line_height(gpui::relative(1.625))
                    .child(question),
            )
        };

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
            .child(div().mt_4().pl(px(28.)).child(facts))
            .children(editing.map(|edit| div().mt(px(20.)).child(edit)))
            .children(revealed.map(|key| {
                div().mt(px(20.)).pl(px(28.)).child(CopyField::new(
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
}
