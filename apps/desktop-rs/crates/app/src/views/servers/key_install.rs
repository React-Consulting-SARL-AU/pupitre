use std::cmp::Ordering;
use std::time::Duration;

use data::servers::Server;
use gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, IntoElement, ParentElement, Render,
    Styled, Subscription, Task, Window, div, relative,
};
use gpui_base::input::{InputEvent, InputState};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonVariant, Callout, CalloutTone, CopyField, Field, IconName, Inset,
    Panel, PhaseState, StatusDot, StatusShape, TextField, Tone, WaitingNotice,
};

use super::access::{KeyInstall, KeyPhase};
use super::store::{Addition, KeyInstallState, ServersArea};
use crate::i18n::{Strings, fill, t};
use crate::views::install::duration::spoken;

const SETTLED: Duration = Duration::from_millis(900);

/// The machine opens with its key, or the reader carries on by hand.
pub struct KeyDone;

/// After an addition: the key goes on the server by itself, with its password once, or by hand.
pub struct KeyInstallView {
    area: Entity<ServersArea>,
    password: Entity<InputState>,
    /// Not done: the machine is not open yet, the reader installs the key by hand.
    by_hand: bool,
    done_label: Option<&'static str>,
    settling: Option<Task<()>>,
    _watched: Vec<Subscription>,
}

impl EventEmitter<KeyDone> for KeyInstallView {}

impl KeyInstallView {
    pub fn new(
        area: Entity<ServersArea>,
        done_label: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let typed = cx.subscribe(&password, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let opened = cx.observe(&area, |view, area, cx| {
            let opened = matches!(
                area.read(cx).key_install,
                KeyInstallState::Done(KeyInstall::Opened { .. })
            );

            if opened && view.settling.is_none() && !view.by_hand {
                view.settling = Some(cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(SETTLED).await;

                    let _ = view.update(cx, |_, cx| cx.emit(KeyDone));
                }));
            }
        });

        if let Some(id) = Self::server_of(&area, cx).map(|server| server.id)
            && area.read(cx).key_install == KeyInstallState::Idle
        {
            area.update(cx, |area, cx| area.install_key(&id, None, cx));
        }

        Self {
            area,
            password,
            by_hand: false,
            done_label,
            settling: None,
            _watched: vec![typed, opened],
        }
    }

    fn server_of(area: &Entity<ServersArea>, cx: &Context<Self>) -> Option<Server> {
        match &area.read(cx).addition {
            Addition::Added { server, .. } => Some(Server::clone(server)),
            Addition::Idle | Addition::Adding | Addition::Failed(_) => None,
        }
    }

    fn install(&mut self, password: Option<String>, cx: &mut Context<Self>) {
        let Some(server) = Self::server_of(&self.area, cx) else {
            return;
        };

        self.by_hand = false;
        self.area
            .update(cx, |area, cx| area.install_key(&server.id, password, cx));
    }

    fn submit_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.password.read(cx).value().to_string();

        self.password
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.install(Some(typed), cx);
    }
}

fn phase_words(strings: &Strings, phase: KeyPhase) -> &'static str {
    match phase {
        KeyPhase::Reaching => strings.servers.key_phase_reaching,
        KeyPhase::Authorizing => strings.servers.key_phase_authorizing,
        KeyPhase::Verifying => strings.servers.key_phase_verifying,
    }
}

fn heading(text: String, cx: &Context<KeyInstallView>) -> gpui::Div {
    div()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(cx.theme().colors.ink)
        .child(text)
}

fn lead(text: String, cx: &Context<KeyInstallView>) -> gpui::Div {
    div()
        .mt_1()
        .line_height(relative(1.625))
        .text_color(cx.theme().colors.ink_3)
        .child(text)
}

/// The public half only, with its copy button: the private key never appears.
fn copy_value(
    id: &'static str,
    label: &'static str,
    help: &'static str,
    value: String,
    cx: &Context<KeyInstallView>,
) -> CopyField {
    let common = &t(cx).common;

    CopyField::new(
        id,
        label,
        value,
        fill(common.copy, &[("label", label)]),
        common.copied,
    )
    .help(help)
}

impl Render for KeyInstallView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.servers;
        let entity = cx.entity().downgrade();

        let (server, public_key, copy_id) = match &self.area.read(cx).addition {
            Addition::Added {
                server,
                public_key: Some(public_key),
                copy_id,
            } => (Server::clone(server), public_key.clone(), copy_id.clone()),
            _ => return div().into_any_element(),
        };
        let state = self.area.read(cx).key_install.clone();

        let working = match state {
            KeyInstallState::Idle => Some(KeyPhase::Reaching),
            KeyInstallState::Working(phase) => Some(phase),
            _ => None,
        };

        if let (Some(phase), false) = (working, self.by_hand) {
            let here = KeyPhase::ALL
                .iter()
                .position(|one| *one == phase)
                .unwrap_or_default();

            let mut waiting =
                WaitingNotice::new("servers-key-installing", words.key_installing_title)
                    .detail(fill(words.key_installing_detail, &[("name", &server.name)]))
                    .elapsed(spoken(cx));

            for (index, one) in KeyPhase::ALL.iter().enumerate() {
                let state = match index.cmp(&here) {
                    Ordering::Less => PhaseState::Done,
                    Ordering::Equal => PhaseState::Running,
                    Ordering::Greater => PhaseState::Ahead,
                };

                waiting = waiting.phase(phase_words(strings, *one), state);
            }

            return waiting.into_any_element();
        }

        if let (KeyInstallState::Done(KeyInstall::Opened { installed }), false) =
            (&state, self.by_hand)
        {
            let title = if *installed {
                words.key_installed_title
            } else {
                words.key_already_open_title
            };

            return Panel::new()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .mt(u(4.))
                                .child(StatusDot::new(StatusShape::Filled, Tone::Ok).size(12.)),
                        )
                        .child(heading(fill(title, &[("name", &server.name)]), cx)),
                )
                .into_any_element();
        }

        if let (KeyInstallState::Done(KeyInstall::Password { retry }), false) =
            (&state, self.by_hand)
        {
            let refused = retry.then_some(words.key_password_refused);
            let typed = !self.password.read(cx).value().is_empty();
            let submit = entity.clone();
            let entered = entity.clone();
            let skip = entity;

            return Panel::new()
                .inset(Inset::Lg)
                .child(heading(
                    fill(words.key_password_title, &[("name", &server.name)]),
                    cx,
                ))
                .child(lead(
                    fill(
                        words.key_password_intro,
                        &[("user", &server.user), ("host", &server.host)],
                    ),
                    cx,
                ))
                .child(
                    div().mt(u(20.)).max_w(u(384.)).child(
                        Field::new(
                            words.key_password_label,
                            TextField::line(&self.password)
                                .wrong(refused.is_some())
                                .on_submit(move |window, cx| {
                                    entered
                                        .update(cx, |view, cx| {
                                            if !view.password.read(cx).value().is_empty() {
                                                view.submit_password(window, cx);
                                            }
                                        })
                                        .ok();
                                }),
                        )
                        .required(true)
                        .help(words.key_password_help)
                        .problem(refused),
                    ),
                )
                .child(
                    div()
                        .mt(u(20.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("servers-key-password-submit", words.key_password_submit)
                                .icon(IconName::KeyRound)
                                .variant(ButtonVariant::Inverse)
                                .disabled(!typed)
                                .on_click(move |_, window, cx| {
                                    submit
                                        .update(cx, |view, cx| view.submit_password(window, cx))
                                        .ok();
                                }),
                        )
                        .child(
                            Button::new("servers-key-password-skip", words.key_password_skip)
                                .variant(ButtonVariant::Discreet)
                                .on_click(move |_, _, cx| {
                                    skip.update(cx, |view, cx| {
                                        view.by_hand = true;
                                        cx.notify();
                                    })
                                    .ok();
                                }),
                        ),
                )
                .into_any_element();
        }

        let refusal: Option<AnyElement> = match &state {
            KeyInstallState::Done(KeyInstall::Manual(phrase)) => Some((CalloutTone::Warn, phrase)),
            KeyInstallState::Failed(phrase) => Some((CalloutTone::Danger, phrase)),
            _ => None,
        }
        .map(|(tone, phrase)| {
            let (message, fix) = phrase.said(strings);
            let retry = entity.clone();

            Callout::new(tone, message)
                .fix(fix)
                .action(
                    Button::new("servers-key-retry", strings.common.retry)
                        .icon(IconName::RefreshCw)
                        .on_click(move |_, _, cx| {
                            retry.update(cx, |view, cx| view.install(None, cx)).ok();
                        }),
                )
                .into_any_element()
        });

        let done = entity;

        div()
            .flex()
            .flex_col()
            .gap(u(ui::tokens::SPACE_GUTTER))
            .children(refusal)
            .child(
                Panel::new()
                    .inset(Inset::Lg)
                    .child(heading(
                        fill(words.key_title, &[("name", &server.name)]),
                        cx,
                    ))
                    .child(lead(words.key_intro.to_owned(), cx))
                    .child(
                        div()
                            .mt(u(20.))
                            .flex()
                            .flex_col()
                            .gap(u(20.))
                            .child(copy_value(
                                "servers-key-copy-public",
                                words.field_public_key,
                                words.key_public_help,
                                public_key,
                                cx,
                            ))
                            .children(copy_id.map(|line| {
                                copy_value(
                                    "servers-key-copy-command",
                                    words.key_command_label,
                                    words.key_command_help,
                                    line,
                                    cx,
                                )
                            })),
                    )
                    .child(
                        div().mt(u(20.)).child(
                            Button::new(
                                "servers-key-done",
                                self.done_label.unwrap_or(words.key_done),
                            )
                            .variant(ButtonVariant::Inverse)
                            .on_click(move |_, _, cx| {
                                done.update(cx, |_, cx| cx.emit(KeyDone)).ok();
                            }),
                        ),
                    ),
            )
            .into_any_element()
    }
}
