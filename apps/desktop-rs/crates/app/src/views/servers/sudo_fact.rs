use std::time::Duration;

use data::sudo::SudoPasswordState;
use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, Entity, IntoElement, ParentElement,
    Render, Styled, Subscription, Task, Window, div,
};
use gpui_base::input::{InputEvent, InputState};
use ui::{
    ActiveTheme, Button, ButtonVariant, Dialog, Fact, Field, IconButton, IconName, TextField,
    TypeExt,
};

use crate::i18n::t;
use crate::runtime::sudo::{SudoPasswords, enter};

const MASK: &str = "••••-••••-••••-••••-••••-••••";
const FEEDBACK: Duration = Duration::from_millis(1600);

/// The sudo password of `dev` on one server: masked, shown once on demand, copied, or typed in when absent.
pub struct SudoFact {
    server: String,
    state: Option<SudoPasswordState>,
    /// Held by this view only while shown: never in a store.
    shown: Option<String>,
    copied: bool,
    entering: bool,
    password: Entity<InputState>,
    problem: Option<String>,
    reading: Option<Task<()>>,
    trying: Option<Task<()>>,
    feedback: Option<Task<()>>,
    _typed: Subscription,
}

/// The fact for a server, kept across frames so a reveal or an open dialog survives the next draw.
pub fn sudo_fact(server: &str, window: &mut Window, cx: &mut App) -> Entity<SudoFact> {
    let id = server.to_owned();

    let key = gpui::ElementId::Name(format!("sudo-fact-{server}").into());

    window.use_keyed_state(key, cx, move |window, cx| SudoFact::new(&id, window, cx))
}

impl SudoFact {
    fn new(server: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let typed = cx.subscribe(&password, |fact, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                fact.problem = None;
                cx.notify();
            }
        });

        let mut fact = Self {
            server: server.to_owned(),
            state: None,
            shown: None,
            copied: false,
            entering: false,
            password,
            problem: None,
            reading: None,
            trying: None,
            feedback: None,
            _typed: typed,
        };

        fact.read(cx);
        fact
    }

    /// The keychain is read off the interface thread: it may ask the system.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let passwords = SudoPasswords::get(cx);
        let server = self.server.clone();

        self.reading = Some(cx.spawn(async move |fact, cx| {
            let state = cx
                .background_executor()
                .spawn(async move { passwords.state(&server) })
                .await;

            let _ = fact.update(cx, |fact, cx| {
                fact.state = Some(state);
                cx.notify();
            });
        }));
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.shown = match self.shown {
            Some(_) => None,
            None => SudoPasswords::get(cx).reveal(&self.server),
        };
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(password) = SudoPasswords::get(cx).reveal(&self.server) else {
            return;
        };

        cx.write_to_clipboard(ClipboardItem::new_string(password));
        self.copied = true;
        self.feedback = Some(cx.spawn(async move |fact, cx| {
            cx.background_executor().timer(FEEDBACK).await;

            let _ = fact.update(cx, |fact, cx| {
                fact.copied = false;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.entering = false;
        self.problem = None;
        self.password
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    /// Kept only once sudo on the server accepted it.
    fn keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.password.read(cx).value().to_string();

        if typed.is_empty() || self.trying.is_some() {
            return;
        }

        self.password
            .update(cx, |input, cx| input.set_value("", window, cx));

        let tried = enter(&self.server, typed, cx);

        self.trying = Some(cx.spawn_in(window, async move |fact, cx| {
            let outcome = tried.await;

            let _ = fact.update_in(cx, |fact, window, cx| {
                fact.trying = None;

                match outcome {
                    Ok(_) => {
                        fact.close(window, cx);
                        fact.read(cx);
                    }
                    Err(refused) => {
                        let (message, fix) = refused.said(t(cx));

                        fact.problem = Some(match fix {
                            Some(fix) => format!("{message} {fix}"),
                            None => message,
                        });
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify();
    }

    fn dialog(&self, cx: &mut Context<Self>) -> Dialog {
        let strings = t(cx);
        let words = &strings.sudo;
        let typed = !self.password.read(cx).value().is_empty();
        let this = cx.entity();
        let (close, cancel, submit, confirm) = (this.clone(), this.clone(), this.clone(), this);

        Dialog::new("sudo-enter", words.password_enter, self.entering)
            .on_close(move |window, cx| close.update(cx, |fact, cx| fact.close(window, cx)))
            .child(
                Field::new(
                    words.password_label,
                    TextField::line(&self.password)
                        .wrong(self.problem.is_some())
                        .on_submit(move |window, cx| {
                            submit.update(cx, |fact, cx| fact.keep(window, cx));
                        }),
                )
                .required(true)
                .help(words.enter_help)
                .problem(self.problem.clone()),
            )
            .action(
                Button::new("sudo-enter-cancel", strings.common.cancel)
                    .variant(ButtonVariant::Discreet)
                    .on_click(move |_, window, cx| {
                        cancel.update(cx, |fact, cx| fact.close(window, cx));
                    }),
            )
            .action(
                Button::new("sudo-enter-confirm", words.enter_confirm)
                    .icon(IconName::KeyRound)
                    .variant(ButtonVariant::Inverse)
                    .disabled(!typed)
                    .loading(self.trying.is_some())
                    .on_click(move |_, window, cx| {
                        confirm.update(cx, |fact, cx| fact.keep(window, cx));
                    }),
            )
    }

    fn absent(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let words = &t(cx).sudo;
        let colors = cx.theme().colors;
        let open = cx.entity();
        let dialog = self.dialog(cx);

        Fact::new(
            words.password_label,
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().text_color(colors.ink_3).child(words.password_absent))
                .child(
                    IconButton::new("sudo-enter-open", IconName::KeyRound, words.password_enter)
                        .variant(ButtonVariant::Discreet)
                        .glyph(12.)
                        .on_click(move |_, _, cx| {
                            open.update(cx, |fact, cx| {
                                fact.entering = true;
                                cx.notify();
                            });
                        }),
                )
                .child(dialog),
        )
        .prose()
        .into_any_element()
    }

    fn held(&self, kept: bool, cx: &mut Context<Self>) -> AnyElement {
        let words = &t(cx).sudo;
        let (toggle, copy) = (cx.entity(), cx.entity());
        let shown = self.shown.is_some();

        Fact::new(
            words.password_label,
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .whitespace_nowrap()
                        .font_data()
                        .child(self.shown.clone().unwrap_or_else(|| MASK.to_owned())),
                )
                .child(
                    IconButton::new(
                        "sudo-password-toggle",
                        if shown {
                            IconName::EyeOff
                        } else {
                            IconName::Eye
                        },
                        if shown {
                            words.password_hide
                        } else {
                            words.password_reveal
                        },
                    )
                    .variant(ButtonVariant::Discreet)
                    .glyph(12.)
                    .on_click(move |_, _, cx| toggle.update(cx, |fact, cx| fact.toggle(cx))),
                )
                .child(
                    IconButton::new(
                        "sudo-password-copy",
                        if self.copied {
                            IconName::Check
                        } else {
                            IconName::Copy
                        },
                        if self.copied {
                            words.password_copied
                        } else {
                            words.password_copy
                        },
                    )
                    .variant(ButtonVariant::Discreet)
                    .glyph(12.)
                    .on_click(move |_, _, cx| copy.update(cx, |fact, cx| fact.copy(cx))),
                ),
        )
        .detail(if kept {
            words.password_kept
        } else {
            words.password_unkept
        })
        .into_any_element()
    }
}

impl Render for SudoFact {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.state {
            None => div().into_any_element(),
            Some(SudoPasswordState { held: false, .. }) => self.absent(cx),
            Some(SudoPasswordState { kept, .. }) => self.held(kept, cx),
        }
    }
}
