use data::servers::Server;
use data::ssh_config::Origin;
use gpui::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div,
};
use ui::scale::u;
use ui::tokens::{RADIUS_MD, SPACE_GUTTER};
use ui::{ActiveTheme, Button, Icon, IconName, Section, TypeExt};

use super::machine::{Event, ServerStage};
use super::organization_note::organization_note;
use super::store::Onboarding;
use crate::i18n::t;
use crate::stores::account::AccountArea;
use crate::views::fleet;
use crate::views::scaffold::Screen;
use crate::views::servers::{
    AddForm, Addition, FormCancelled, HostKeys, KeyDone, KeyInstallView, ServersArea, config_label,
    host_key_alert,
};

/// The machine to install: one already listed, a new one, then its key.
pub struct ServerStep {
    area: Entity<ServersArea>,
    onboarding: Entity<Onboarding>,
    form: Option<Entity<AddForm>>,
    key: Option<Entity<KeyInstallView>>,
    _subscriptions: Vec<Subscription>,
}

impl ServerStep {
    pub fn new(
        onboarding: Entity<Onboarding>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let area = ServersArea::get(cx);
        let observed = cx.observe_in(&area, window, |step, area, window, cx| {
            step.follow(&area, window, cx);
        });
        let host_keys = HostKeys::get(cx);
        let account = AccountArea::get(cx);
        let redrawn = [
            cx.observe(&host_keys, |_, _, cx| cx.notify()),
            cx.observe(&account, |_, _, cx| cx.notify()),
        ];

        let mut subscriptions = vec![observed];

        subscriptions.extend(redrawn);

        if let Some(active) = area.read(cx).active().map(str::to_owned) {
            host_keys.update(cx, |keys, cx| keys.check(&active, cx));
        }

        let mut step = Self {
            area,
            onboarding,
            form: None,
            key: None,
            _subscriptions: subscriptions,
        };

        if step.area.read(cx).servers().is_empty() {
            step.open_form(window, cx);
        }

        step
    }

    pub fn stage(&self) -> ServerStage {
        if self.key.is_some() {
            ServerStage::Key
        } else if self.form.is_some() {
            ServerStage::Add
        } else {
            ServerStage::Pick
        }
    }

    fn chosen(&mut self, id: String, cx: &mut Context<Self>) {
        self.area.update(cx, |area, cx| {
            area.forget_addition(cx);
            area.activate(&id, cx);
        });
        self.onboarding.update(cx, |onboarding, cx| {
            onboarding.send(Event::ServerChosen { server_id: id }, cx);
        });
    }

    /// A system host has no key to lay; otherwise the new key takes the next screen.
    fn follow(&mut self, area: &Entity<ServersArea>, window: &mut Window, cx: &mut Context<Self>) {
        let added = match &area.read(cx).addition {
            Addition::Added {
                server, public_key, ..
            } => Some((server.id.clone(), public_key.is_some())),
            Addition::Idle | Addition::Adding | Addition::Failed(_) => None,
        };

        let Some((id, with_key)) = added.filter(|_| self.form.is_some()) else {
            return;
        };

        self.form = None;

        if !with_key {
            self.chosen(id, cx);
            return;
        }

        let inspect = t(cx).servers.key_inspect;
        let view = cx.new(|cx| KeyInstallView::new(area.clone(), Some(inspect), window, cx));
        let done = cx.subscribe(&view, move |step, _, _: &KeyDone, cx| {
            step.key = None;
            step.chosen(id.clone(), cx);
        });

        self.key = Some(view);
        self._subscriptions.push(done);
        cx.notify();
    }

    fn open_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cancellable = !self.area.read(cx).servers().is_empty();
        let area = self.area.clone();
        let form = cx.new(|cx| AddForm::new(area, cancellable, window, cx));
        let cancelled = cx.subscribe(&form, |step, _, _: &FormCancelled, cx| {
            step.form = None;
            step.area.update(cx, |area, cx| area.forget_addition(cx));
            cx.notify();
        });

        self.form = Some(form);
        self._subscriptions.push(cancelled);
        cx.notify();
    }

    fn choice(&self, server: &Server, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let strings = t(cx);
        let colors = cx.theme().colors;
        let step = cx.entity().downgrade();
        let id = server.id.clone();
        let address = if server.origin == Origin::System {
            server.host.clone()
        } else {
            format!("{}@{}:{}", server.user, server.host, server.port)
        };

        div()
            .id(format!("onboarding-choice-{id}"))
            .flex()
            .items_center()
            .gap_3()
            .w_full()
            .p_4()
            .rounded(u(RADIUS_MD))
            .border_1()
            .border_color(colors.line)
            .bg(colors.surface)
            .cursor_pointer()
            .hover(|style| style.border_color(colors.line_strong).bg(colors.raised))
            .on_click(move |_, _, cx| {
                let id = id.clone();

                step.update(cx, |step, cx| step.chosen(id, cx)).ok();
            })
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(colors.ink)
                            .child(server.name.clone()),
                    )
                    .child(
                        div()
                            .mt(u(2.))
                            .font_data()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(format!("{address} · {}", config_label(server, strings))),
                    ),
            )
            .child(Icon::new(IconName::ArrowRight, colors.ink_3).size(14.))
    }
}

impl Render for ServerStep {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.onboarding;
        let stage = self.stage();
        let title = match stage {
            ServerStage::Pick => words.server_pick_title,
            ServerStage::Add => words.server_add_title,
            ServerStage::Key => words.server_key_title,
        };
        let servers = self.area.read(cx).servers().to_vec();
        let identity = AccountArea::get(cx)
            .read(cx)
            .state
            .as_ref()
            .and_then(|state| state.view.identity.clone());

        let mut screen = Screen::new("onboarding-server", title)
            .column()
            .plain()
            .children(host_key_alert(&servers, cx));

        if stage != ServerStage::Key {
            screen = screen
                .children(identity.map(|identity| organization_note(&identity, cx)))
                .child(fleet::panel(true, window, cx));
        }

        match stage {
            ServerStage::Key => screen = screen.children(self.key.clone()),
            ServerStage::Add => screen = screen.children(self.form.clone()),
            ServerStage::Pick => {
                let step = cx.entity().downgrade();

                screen = screen.child(
                    Section::new(words.server_known_heading).child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(u(SPACE_GUTTER))
                            .children(servers.iter().map(|server| self.choice(server, cx)))
                            .child(
                                div().flex().child(
                                    Button::new(
                                        "onboarding-add-server",
                                        strings.servers.add_server,
                                    )
                                    .icon(IconName::Plus)
                                    .on_click(
                                        move |_, window, cx| {
                                            step.update(cx, |step, cx| step.open_form(window, cx))
                                                .ok();
                                        },
                                    ),
                                ),
                            ),
                    ),
                );
            }
        }

        screen
    }
}
