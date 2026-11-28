use gpui::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div,
};
use ui::scale::u;
use ui::tokens::{SPACE_GUTTER, SPACE_SECTION};
use ui::{Button, ButtonSize, ButtonVariant, EmptyState, IconName, Inset, Panel, Section};

use super::add_form::{AddForm, FormCancelled};
use super::host_key::{HostKeys, host_key_alert};
use super::key_install::{KeyDone, KeyInstallView};
use super::row_edit::{EditClosed, RowEdit};
use super::store::{Addition, ServersArea};
use crate::i18n::t;
use crate::stores::account::AccountArea;
use crate::views::fleet::Fleet;

/// Settings › Servers: the list, one row per server, the add form and the key that follows an addition.
pub struct ServersPanel {
    pub(super) area: Entity<ServersArea>,
    pub(super) adding: Option<Entity<AddForm>>,
    pub(super) editing: Option<(String, Entity<RowEdit>)>,
    pub(super) confirming: Option<String>,
    keying: Option<Entity<KeyInstallView>>,
    _subscriptions: Vec<Subscription>,
}

/// Settings draws it in its Servers pane; the panel keeps its own open forms across redraws.
pub fn panel(window: &mut Window, cx: &mut App) -> AnyElement {
    window
        .use_keyed_state("servers-panel", cx, ServersPanel::new)
        .into_any_element()
}

impl ServersPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let area = ServersArea::get(cx);
        let observed = cx.observe_in(&area, window, |panel, area, window, cx| {
            panel.follow(&area, window, cx);
        });
        let fleet = Fleet::get(cx);
        let account = AccountArea::get(cx);
        let host_keys = HostKeys::get(cx);
        let redrawn = [
            cx.observe(&fleet, |_, _, cx| cx.notify()),
            cx.observe(&account, |_, _, cx| cx.notify()),
            cx.observe(&host_keys, |_, _, cx| cx.notify()),
        ];

        let active = area.read(cx).active().map(str::to_owned);

        if let Some(active) = active {
            host_keys.update(cx, |keys, cx| keys.check(&active, cx));
        }

        let mut subscriptions = vec![observed];

        subscriptions.extend(redrawn);

        Self {
            area,
            adding: None,
            editing: None,
            confirming: None,
            keying: None,
            _subscriptions: subscriptions,
        }
    }

    /// Members, assignment and revocation live on the console, not here.
    fn console_button(cx: &mut Context<Self>) -> Option<Button> {
        let state = AccountArea::get(cx).read(cx).state.clone()?;

        state.view.identity.as_ref()?;

        let url = state.console_url;

        Some(
            Button::new("servers-console", t(cx).fleet.console_open)
                .icon(IconName::ExternalLink)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| cx.open_url(&url)),
        )
    }

    /// A refusal keeps the form open so the typed values survive next to the remedy.
    fn follow(&mut self, area: &Entity<ServersArea>, window: &mut Window, cx: &mut Context<Self>) {
        let added_key = match &area.read(cx).addition {
            Addition::Added { public_key, .. } => Some(public_key.is_some()),
            Addition::Idle | Addition::Adding | Addition::Failed(_) => None,
        };

        if let (Some(with_key), Some(_)) = (added_key, self.adding.as_ref()) {
            self.adding = None;

            // A system host already opens the machine: there is no key to install.
            if with_key {
                let view = cx.new(|cx| KeyInstallView::new(area.clone(), None, window, cx));
                let done = cx.subscribe(&view, |panel, _, _: &KeyDone, cx| {
                    panel.keying = None;
                    panel.area.update(cx, |area, cx| area.forget_addition(cx));
                });

                self.keying = Some(view);
                self._subscriptions.push(done);
            } else {
                area.update(cx, |area, cx| area.forget_addition(cx));
            }
        }

        if let Some((id, _)) = &self.editing
            && area.read(cx).server(id).is_none()
        {
            self.editing = None;
        }

        cx.notify();
    }

    pub(super) fn open_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let area = self.area.clone();
        let form = cx.new(|cx| AddForm::new(area, true, window, cx));
        let cancelled = cx.subscribe(&form, |panel, _, _: &FormCancelled, cx| {
            panel.adding = None;
            panel.area.update(cx, |area, cx| area.forget_addition(cx));
            cx.notify();
        });

        self.adding = Some(form);
        self._subscriptions.push(cancelled);
        cx.notify();
    }

    pub(super) fn toggle_edit(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.as_ref().is_some_and(|(open, _)| open == id) {
            self.close_edit(cx);
            return;
        }

        let Some(server) = self.area.read(cx).server(id).cloned() else {
            return;
        };

        let area = self.area.clone();
        let edit = cx.new(|cx| RowEdit::new(area, server, window, cx));
        let closed = cx.subscribe(&edit, |panel, _, _: &EditClosed, cx| panel.close_edit(cx));

        self.area.update(cx, |area, cx| area.forget_edit(cx));
        self.editing = Some((id.to_owned(), edit));
        self._subscriptions.push(closed);
        cx.notify();
    }

    fn close_edit(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        self.area.update(cx, |area, cx| area.forget_edit(cx));
        cx.notify();
    }

    fn add_button(&self, variant: ButtonVariant, cx: &mut Context<Self>) -> Button {
        let panel = cx.entity().downgrade();

        Button::new("servers-add", t(cx).servers.add_server)
            .icon(IconName::Plus)
            .variant(variant)
            .size(if variant == ButtonVariant::Inverse {
                ButtonSize::Md
            } else {
                ButtonSize::Sm
            })
            .on_click(move |_, window, cx| {
                panel
                    .update(cx, |panel, cx| panel.open_form(window, cx))
                    .ok();
            })
    }

    fn empty(&self, cx: &mut Context<Self>) -> Panel {
        let mut empty = EmptyState::new(t(cx).servers.panel_empty_title).icon(IconName::Server);

        if self.adding.is_none() {
            empty = empty.action(self.add_button(ButtonVariant::Inverse, cx));
        }

        Panel::new().inset(Inset::None).child(empty)
    }
}

impl Render for ServersPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let servers = self.area.read(cx).servers().to_vec();
        let active = self.area.read(cx).active().map(str::to_owned);
        let heading = t(cx).servers.panel_heading;

        let mut section = Section::new(heading);

        if let Some(console) = Self::console_button(cx) {
            section = section.action(console);
        }

        if !servers.is_empty() && self.adding.is_none() {
            section = section.action(self.add_button(ButtonVariant::Default, cx));
        }

        let body = if servers.is_empty() {
            self.empty(cx).into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(u(SPACE_GUTTER))
                .children(servers.iter().map(|server| {
                    self.row(server, active.as_deref() == Some(&server.id), window, cx)
                }))
                .into_any_element()
        };

        let alert = host_key_alert(&servers, cx);

        div()
            .flex()
            .flex_col()
            .gap(u(SPACE_SECTION))
            .children(alert)
            .child(section.child(body))
            .child(crate::views::fleet::panel(false, window, cx))
            .children(self.adding.clone())
            .children(self.keying.clone())
    }
}
