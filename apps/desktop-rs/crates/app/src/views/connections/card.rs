use std::time::SystemTime;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, Styled, Subscription, Window, div, prelude::FluentBuilder, relative,
};
use gpui_base::input::{InputEvent, InputState};
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, ConfirmButton,
    ErrorNotice, Field, FieldText, Hint, RadioGroup, RadioOption, StatusDot, StatusShape,
    TextField, Tone, TypeExt,
};

use crate::format::since;
use crate::i18n::{Strings, fill, locale, t};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::catalog::store::Catalog;
use crate::views::connections::descriptors::{Descriptor, Setting};
use crate::views::connections::providers::Settings;
use crate::views::connections::store::{
    ConnectionsStore, Health, Refused, Scope, Status, forget_scope,
};

/// Electron's `ConnectionCard`: the token form while absent, the account and its gestures once connected.
pub struct ConnectionCard {
    descriptor: Descriptor,
    /// Inside a service's configuration: no intro, the block says why the account is asked.
    compact: bool,
    store: Entity<ConnectionsStore>,
    token: Entity<InputState>,
    settings: Vec<(Setting, Entity<InputState>)>,
    chosen: Option<String>,
    _subscriptions: Vec<Subscription>,
}

pub fn forget_question(strings: &Strings, scope: &Scope, server: Option<&str>) -> String {
    let words = &strings.connections;

    match server.filter(|_| scope.known) {
        None => words.forget_question_unknown.to_owned(),
        Some(server) if scope.modules.is_empty() => {
            fill(words.forget_question_unused, &[("server", server)])
        }
        Some(server) => fill(
            words.forget_question_used,
            &[("modules", &scope.modules.join(", ")), ("server", server)],
        ),
    }
}

fn input(window: &mut Window, cx: &mut App, masked: bool, initial: &str) -> Entity<InputState> {
    cx.new(|cx| {
        let mut state = InputState::new(window, cx).masked(masked);

        state.set_value(initial.to_owned(), window, cx);
        state
    })
}

impl ConnectionCard {
    pub fn new(
        descriptor: Descriptor,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = ConnectionsStore::get(cx);
        let token = input(window, cx, true, "");
        let settings: Vec<(Setting, Entity<InputState>)> = descriptor
            .settings
            .iter()
            .map(|setting| (*setting, input(window, cx, false, setting.initial())))
            .collect();
        let mut subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe_in(&token, window, |card, _, event, _, cx| {
                card.retyped(event, cx);
            }),
        ];

        for (_, state) in &settings {
            subscriptions.push(cx.subscribe_in(state, window, |card, _, event, _, cx| {
                card.retyped(event, cx);
            }));
        }

        Self {
            descriptor,
            compact,
            store,
            token,
            settings,
            chosen: None,
            _subscriptions: subscriptions,
        }
    }

    /// Another token or setting may open other accounts: the choice offered is dropped.
    fn retyped(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Change => {
                let kind = self.descriptor.kind;

                self.chosen = None;
                self.store
                    .update(cx, |store, cx| store.drop_choice(kind, cx));
                cx.notify();
            }
            InputEvent::PressEnter { .. } if self.ready(cx) => self.submit(cx),
            _ => {}
        }
    }

    fn given(&self, cx: &App) -> Settings {
        self.settings
            .iter()
            .map(|(setting, state)| {
                (
                    setting.key().to_owned(),
                    state.read(cx).value().to_string(),
                )
            })
            .collect()
    }

    fn ready(&self, cx: &App) -> bool {
        let choosing = self
            .store
            .read(cx)
            .choices
            .contains_key(self.descriptor.kind);

        !self.token.read(cx).value().trim().is_empty()
            && self.given(cx).values().all(|value| !value.trim().is_empty())
            && (!choosing || self.chosen.is_some())
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let kind = self.descriptor.kind;
        let token = self.token.read(cx).value().to_string();
        let settings = self.given(cx);
        let chosen = self.chosen.clone();

        self.store.update(cx, |store, cx| {
            store.connect(kind, &token, chosen, settings, cx);
        });
    }

    /// The form is emptied once the account is held, so the token never lingers on screen.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.token
            .update(cx, |state, cx| state.set_value(String::new(), window, cx));

        for (setting, state) in &self.settings {
            state.update(cx, |state, cx| {
                state.set_value(setting.initial().to_owned(), window, cx);
            });
        }

        self.chosen = None;
    }

    fn scope(&self, cx: &App) -> (Scope, Option<String>) {
        let servers = Servers::get(cx).read(cx);
        let server = servers.server().map(|server| server.name.clone());
        let active = servers.active();
        let installed: Vec<String> = cx
            .try_global::<crate::stores::snapshot::Held>()
            .map(|_| ())
            .and_then(|()| Snapshot::get(cx).read(cx).of(active).cloned())
            .map(|snapshot| {
                snapshot
                    .services
                    .iter()
                    .map(|service| service.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        let catalog = Catalog::get_existing(cx);
        let manifests = catalog
            .as_ref()
            .map(|catalog| catalog.read(cx))
            .filter(|catalog| catalog.server.as_deref() == active)
            .and_then(|catalog| catalog.view())
            .map(|view| view.manifests.clone());

        (
            forget_scope(self.descriptor.kind, &installed, manifests.as_deref()),
            server,
        )
    }

    fn connected(
        &self,
        account: Option<&data::connections::ConnectionAccount>,
        sealed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let strings = t(cx);
        let words = &strings.connections;
        let colors = cx.theme().colors;
        let kind = self.descriptor.kind;
        let store = self.store.read(cx);
        let busy = store.busy.as_deref() == Some(kind);
        let health = store.health.get(kind).cloned();
        let (scope, server) = self.scope(cx);
        let status = account.map_or_else(
            || words.held.to_owned(),
            |account| fill(words.connected, &[("account", &account.name)]),
        );
        let verify = self.descriptor.named.then(|| {
            let store = self.store.clone();

            Button::new(SharedString::from(format!("connection-verify-{kind}")), words.verify)
                .size(ButtonSize::Sm)
                .loading(matches!(health, Some(Health::Checking)))
                .on_click(move |_, _, cx| {
                    store.update(cx, |store, cx| store.verify(kind, cx));
                })
        });
        let forget = {
            let store = self.store.clone();

            ConfirmButton::new(
                SharedString::from(format!("connection-forget-{kind}")),
                words.forget,
                forget_question(strings, &scope, server.as_deref()),
                words.forget_confirm,
                strings.common.cancel,
            )
            .size(ButtonSize::Sm)
            .disabled(busy)
            .on_confirm(move |_, cx| {
                store.update(cx, |store, cx| store.forget(kind, cx));
            })
        };

        div()
            .debug_selector(move || format!("connection-connected-{kind}"))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .text_control()
                                    .text_color(colors.ink)
                                    .child(status),
                            )
                            .when(!sealed, |column| {
                                column.child(
                                    div()
                                        .mt_1()
                                        .text_small()
                                        .text_color(colors.warn)
                                        .child(words.unsealed),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .children(verify)
                            .child(forget),
                    ),
            )
            .children(health.map(|health| health_line(kind, &health, cx)))
            .into_any_element()
    }

    fn form(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let strings = t(cx);
        let words = self.descriptor.words(strings);
        let kind = self.descriptor.kind;
        let store = self.store.read(cx);
        let busy = store.busy.as_deref() == Some(kind);
        let accounts = store.choices.get(kind).cloned();
        let problem = store.problems.get(kind).cloned();
        let ready = self.ready(cx);
        let colors = cx.theme().colors;
        let url = self.descriptor.url;
        let hint = Hint::new(
            SharedString::from(format!("connection-hint-{kind}")),
            fill(strings.config.hint_about, &[("label", words.token_label)]),
            words.token_hint,
        )
        .link(strings.config.hint_open, move |_, cx| cx.open_url(url));
        let token = TextField::line(&self.token)
            .text(FieldText::Prose)
            .on_submit(window.listener_for(&cx.entity(), |card: &mut Self, _, _, cx| {
                if card.ready(cx) {
                    card.submit(cx);
                }
            }));

        div()
            .debug_selector(move || format!("connection-form-{kind}"))
            .flex()
            .flex_col()
            .gap_3()
            .when_some(words.intro.filter(|_| !self.compact), |form, intro| {
                form.child(
                    div()
                        .line_height(relative(1.625))
                        .text_color(colors.ink_3)
                        .child(intro),
                )
            })
            .children(self.settings.iter().map(|(setting, state)| {
                let (label, help) = setting.words(strings);

                Field::new(label, TextField::line(state))
                    .required(true)
                    .help(help)
            }))
            .child(
                Field::new(words.token_label, token)
                    .required(true)
                    .help(words.token_help)
                    .hint(hint),
            )
            .when_some(accounts, |form, accounts| {
                form.child(self.account_choice(&accounts, cx))
            })
            .when_some(problem, |form, problem| {
                let (message, fix) = problem.worded(strings);

                form.child(
                    ErrorNotice::new(SharedString::from(format!("connection-problem-{kind}")), message)
                        .fix(Some(fix))
                        .bare(),
                )
            })
            .child(
                div().child(
                    Button::new(SharedString::from(format!("connection-save-{kind}")), strings.connections.save)
                        .variant(ButtonVariant::Primary)
                        .size(ButtonSize::Sm)
                        .disabled(!ready)
                        .loading(busy)
                        .on_click(cx.listener(|card, _, _, cx| card.submit(cx))),
                ),
            )
            .into_any_element()
    }

    /// A token may open several accounts; silently taking the first one listed showed zones from the wrong one.
    fn account_choice(
        &self,
        accounts: &[data::connections::ConnectionAccount],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let words = &t(cx).connections;
        let colors = cx.theme().colors;
        let kind = self.descriptor.kind;
        let group = accounts.iter().fold(
            RadioGroup::new(
                SharedString::from(format!("connections-{kind}-account")),
                words.accounts_label,
                self.chosen.clone().unwrap_or_default(),
            ),
            |group, account| {
                group.option(
                    RadioOption::new(account.id.clone(), account.name.clone())
                        .detail(account.id.clone()),
                )
            },
        );

        div()
            .debug_selector(move || format!("connection-accounts-{kind}"))
            .flex()
            .flex_col()
            .gap_2()
            .rounded(gpui::px(ui::tokens::RADIUS_MD))
            .border_1()
            .border_color(colors.line)
            .p_3()
            .child(ui::Label::new(words.accounts_label))
            .child(
                div()
                    .text_small()
                    .line_height(relative(1.625))
                    .text_color(colors.ink_3)
                    .child(words.accounts_help),
            )
            .child(group.on_change(cx.listener(|card, picked: &SharedString, _, cx| {
                card.chosen = Some(picked.to_string());
                cx.notify();
            })))
            .into_any_element()
    }
}

fn health_line(kind: &str, health: &Health, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.connections;
    let colors = cx.theme().colors;
    let line = |dot: StatusDot, text: String| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .font_data()
            .text_small()
            .text_color(colors.ink_3)
            .child(dot)
            .child(text)
            .into_any_element()
    };

    match health {
        Health::Checking => line(
            StatusDot::new(StatusShape::Breathing, Tone::Neutral)
                .id(SharedString::from(format!("connection-checking-{kind}"))),
            words.health_checking.to_owned(),
        ),
        Health::Unaskable => div()
            .text_small()
            .line_height(relative(1.625))
            .text_color(colors.ink_3)
            .child(words.health_unaskable)
            .into_any_element(),
        Health::Refused(refused) => {
            let (message, fix) = refused.worded(strings);

            Callout::new(CalloutTone::Danger, message)
                .fix(Some(fix))
                .bare()
                .into_any_element()
        }
        Health::Answered { account, at } => line(
            StatusDot::new(StatusShape::Filled, Tone::Ok),
            fill(
                words.health_answered,
                &[
                    ("account", account),
                    ("when", &since(locale(cx), *at, SystemTime::now())),
                ],
            ),
        ),
    }
}

impl Render for ConnectionCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.store.read(cx).status(self.descriptor.kind);

        match status {
            Status::Connected { account, sealed } => {
                if !self.token.read(cx).value().is_empty() {
                    self.clear(window, cx);
                }

                self.connected(account.as_ref(), sealed, cx)
            }
            Status::Absent => self.form(window, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_the_modules_only_when_the_catalogue_was_read() {
        let strings = crate::i18n::Locale::En.strings();
        let unknown = forget_question(strings, &Scope::default(), Some("Atelier"));
        let unused = forget_question(
            strings,
            &Scope {
                known: true,
                modules: Vec::new(),
            },
            Some("Atelier"),
        );
        let used = forget_question(
            strings,
            &Scope {
                known: true,
                modules: vec!["exposure.cloudflare".to_owned()],
            },
            Some("Atelier"),
        );

        assert!(unknown.starts_with("The token leaves this computer; every server"));
        assert!(unused.contains("No installed service of Atelier"));
        assert!(used.contains("On Atelier, exposure.cloudflare use it"));
    }
}
