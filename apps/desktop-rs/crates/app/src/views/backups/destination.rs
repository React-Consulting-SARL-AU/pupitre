//! Electron's `BackupsDestination`, `BackupConnectionForm` and `BackupsReset`: where this server backs up, this
//! computer's connection applied to it, and the way back to the setup.

use std::rc::Rc;

use data::backup::{BackupConnectionInput, BackupStorage};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div,
};
use serde_json::Value;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, CheckLine, ConfirmButton,
    Fact, FactList, Flush, Icon, IconName, Inset, Link, Panel, Section, TypeExt,
};

use crate::i18n::t;
use crate::views::backups::connect::{drifts_from, fingerprint, storage_of};
use crate::views::backups::connection::{BackupConnection, Identity};
use crate::views::backups::phrase::{PhraseForm, identity_choice};
use crate::views::backups::problem::notice;
use crate::views::backups::setup::apply_outcome;
use crate::views::backups::storage_form::StorageForm;
use crate::views::backups::store::BackupsPage;
use crate::views::catalog::manifest::Module;
use crate::views::config::problem::stray_problems;

fn text(value: Option<Value>) -> String {
    value
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The bucket as the server recorded it.
fn server_storage(page: &BackupsPage, cx: &App) -> BackupStorage {
    let draft = page.draft.read(cx);
    let value = |key: &str| draft.value(key, cx);

    BackupStorage {
        endpoint: text(value("endpoint")),
        region: text(value("region")),
        bucket: text(value("bucket")),
        prefix: text(value("prefix")),
        path_style: value("path_style") != Some(Value::Bool(false)),
        access_key_id: text(value("access_key_id")),
    }
}

pub type Done = Rc<dyn Fn(&mut App)>;

/// What the form does once the connection is kept, and where Cancel goes back to.
pub struct FormEnds {
    pub save_label: &'static str,
    pub saved: Done,
    pub cancel: Option<Done>,
}

/// Electron's `BackupConnectionForm`: the bucket, the key, and maybe the passphrase.
pub struct ConnectionForm {
    connection: Entity<BackupConnection>,
    module: Module,
    start: BackupStorage,
    held: bool,
    renewing: bool,
    ends: FormEnds,
    storage: Entity<StorageForm>,
    phrase: Entity<PhraseForm>,
    _observed: Vec<Subscription>,
}

impl ConnectionForm {
    pub fn new(
        connection: Entity<BackupConnection>,
        module: Module,
        start: BackupStorage,
        held: bool,
        ends: FormEnds,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let storage = cx.new(|cx| StorageForm::new(module.clone(), &start, held, window, cx));
        let phrase = cx.new(|cx| PhraseForm::new(window, cx));
        let observed = vec![
            cx.observe(&storage, |_, _, cx| cx.notify()),
            cx.observe(&phrase, |_, _, cx| cx.notify()),
            cx.observe(&connection, |_, _, cx| cx.notify()),
        ];

        Self {
            connection,
            module,
            start,
            held,
            renewing: false,
            ends,
            storage,
            phrase,
            _observed: observed,
        }
    }

    fn asks_passphrase(&self, cx: &App) -> bool {
        let identity = &self.connection.read(cx).identity;

        self.renewing
            || (!self.held
                && *identity != Identity::Reading
                && !matches!(identity, Identity::Read(Some(_))))
    }

    fn dirty(&self, cx: &App) -> bool {
        let form = self.storage.read(cx);

        form.storage(cx) != self.start || form.secret(cx).is_some() || self.renewing
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asks = self.asks_passphrase(cx);

        self.storage.update(cx, |form, cx| {
            form.attempted = true;
            cx.notify();
        });
        self.phrase.update(cx, |form, cx| {
            form.attempted = true;
            cx.notify();
        });

        if !self.storage.read(cx).ready(cx) || (asks && !self.phrase.read(cx).ready(cx)) {
            return;
        }

        let form = self.storage.read(cx);
        let input = BackupConnectionInput {
            storage: form.storage(cx),
            secret_access_key: form.secret(cx),
            passphrase: asks.then(|| self.phrase.read(cx).passphrase(cx)),
        };
        let module = self.module.clone();
        let saved = self.ends.saved.clone();
        let handle = window.window_handle();
        let form = cx.entity().downgrade();

        self.connection.update(cx, |connection, cx| {
            connection.save(input, module, cx, move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.storage
                            .update(cx, |storage, cx| storage.clear_secret(window, cx));
                        form.phrase
                            .update(cx, |phrase, cx| phrase.clear(window, cx));
                    });
                });
                saved(cx);
            });
        });
    }
}

impl Render for ConnectionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.backups;
        let colors = cx.theme().colors;
        let connection = self.connection.read(cx);
        let saving = connection.saving;
        let problem = connection
            .problem
            .as_ref()
            .map(|problem| notice("backup-connection-refused", problem, cx).bare());
        let renew = cx.entity();
        let choice = identity_choice(
            self.held,
            &connection.identity,
            self.renewing,
            move |next, _, cx| {
                renew.update(cx, |form, cx| {
                    form.renewing = next;
                    cx.notify();
                });
            },
            cx,
        );
        let guide = words.guide_url;
        let cancel = self.ends.cancel.clone().map(|cancel| {
            Button::new("backup-connection-cancel", words.connection_cancel)
                .icon(IconName::Undo2)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Discreet)
                .on_click(move |_, _, cx| cancel(cx))
        });
        let save = Button::new("backup-connection-save", self.ends.save_label)
            .icon(IconName::Save)
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Inverse)
            .disabled(!self.dirty(cx) || saving)
            .loading(saving)
            .on_click(cx.listener(|form, _, window, cx| form.save(window, cx)));

        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(Icon::new(IconName::ExternalLink, colors.ink_2).size(12.))
                    .child(
                        Link::new("backup-connection-guide", words.guide)
                            .on_click(move |_, _, cx| cx.open_url(guide)),
                    ),
            )
            .child(self.storage.clone())
            .children(choice)
            .children(
                self.asks_passphrase(cx)
                    .then(|| self.phrase.clone().into_any_element()),
            )
            .children(problem)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .children(cancel)
                    .child(save),
            )
    }
}

/// The destination pane: the server's bucket, a warning when it differs from this computer's, and the reset.
pub fn destination(
    page: &Entity<BackupsPage>,
    held: &BackupsPage,
    module: &Module,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let strings = t(cx);
    let words = &strings.backups;
    let connection = held.connection.read(cx);
    let view = connection.view().cloned();
    let read = !matches!(
        connection.held,
        crate::views::backups::connection::Held::Reading
    );
    let server = server_storage(held, cx);
    let recipient = text(held.draft.read(cx).value("recipient", cx));
    let drifting = view
        .as_ref()
        .is_some_and(|view| drifts_from(view, |key| held.draft.read(cx).value(key, cx)));
    let applying = held.applying();
    let editing = held.editing;
    let mut section = Section::new(words.destination_title);

    if !editing {
        let page = page.clone();

        section = section.action(
            Button::new("backup-destination-edit", words.destination_edit)
                .icon(IconName::Pencil)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| {
                    page.update(cx, |page, cx| {
                        page.editing = true;
                        cx.notify();
                    });
                }),
        );
    }

    if view.is_none() && read {
        section = section.child(Callout::new(CalloutTone::Warn, words.destination_no_key));
    }

    if drifting && !editing {
        let page = page.clone();

        section = section.child(
            Callout::new(CalloutTone::Warn, words.destination_drift).action(
                Button::new(
                    "backup-destination-apply-held",
                    words.destination_apply_held,
                )
                .icon(IconName::RefreshCw)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Inverse)
                .loading(applying)
                .on_click(move |_, _, cx| page.update(cx, |page, cx| page.apply_held(cx))),
            ),
        );
    }

    if editing {
        let start = if view.is_some() {
            storage_of(view.as_ref())
        } else {
            server.clone()
        };
        let (saved_page, cancelled_page) = (page.clone(), page.clone());
        let ends = FormEnds {
            save_label: words.destination_save_and_apply,
            // Applied at once, secret key included, so nothing waits on an Apply from another tab.
            saved: Rc::new(move |cx| {
                saved_page.update(cx, |page, cx| {
                    page.editing = false;
                    page.apply_held(cx);
                });
            }),
            cancel: Some(Rc::new(move |cx| {
                cancelled_page.update(cx, |page, cx| {
                    page.editing = false;
                    cx.notify();
                });
            })),
        };
        let (connection, module) = (held.connection.clone(), module.clone());
        let held_key = view.is_some();
        let form = window.use_keyed_state(
            format!("backup-connection-form-{}", held.server),
            cx,
            move |window, cx| {
                ConnectionForm::new(connection, module, start, held_key, ends, window, cx)
            },
        );

        section = section.child(Panel::new().inset(Inset::Lg).child(form));
    } else {
        let resend = (view.is_some() && !drifting).then(|| {
            let page = page.clone();

            div().child(
                Button::new("backup-destination-resend", words.destination_resend)
                    .icon(IconName::RefreshCw)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Discreet)
                    .flush(Flush::Start)
                    .loading(applying)
                    .on_click(move |_, _, cx| page.update(cx, |page, cx| page.apply_held(cx))),
            )
        });

        section = section.child(
            Panel::new().inset(Inset::Lg).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        FactList::new()
                            .columns(2)
                            .child(Fact::token(
                                "backup-destination-bucket",
                                words.field_bucket,
                                server.bucket.clone(),
                            ))
                            .child(Fact::token(
                                "backup-destination-endpoint",
                                words.field_endpoint,
                                server.endpoint.clone(),
                            ))
                            .child(Fact::new(
                                words.field_access_key_id,
                                server.access_key_id.clone(),
                            ))
                            .child(
                                Fact::new(
                                    words.connection_fingerprint,
                                    if recipient.is_empty() {
                                        String::new()
                                    } else {
                                        fingerprint(&recipient)
                                    },
                                )
                                .note(words.connection_fingerprint_detail),
                            ),
                    )
                    .children(resend),
            ),
        );
    }

    let answers = held.draft.read(cx).answers().read(cx);
    let refused = stray_problems(crate::i18n::locale(cx), &answers.shown(), &[], Some(module));

    if !refused.is_empty() && !applying {
        section = section.child(Callout::new(CalloutTone::Danger, refused.join("\n")));
    }

    section = section.children(apply_outcome(held, cx));

    vec![section.into_any_element(), reset(page, held, cx)]
}

fn reset(page: &Entity<BackupsPage>, held: &BackupsPage, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.backups;
    let colors = cx.theme().colors;
    let forget = {
        let page = page.clone();

        CheckLine::new(
            "backup-reset-forget",
            words.reset_forget,
            held.forget_on_reset,
        )
        .detail(words.reset_forget_detail)
        .on_change(move |next, _, cx| {
            page.update(cx, |page, cx| {
                page.forget_on_reset = next;
                cx.notify();
            });
        })
    };
    let confirm = {
        let page = page.clone();
        let forget_connection = held.forget_on_reset;

        ConfirmButton::new(
            "backup-reset-open",
            words.reset_open,
            words.reset_question,
            words.reset_confirm,
            strings.common.cancel,
        )
        .icon(IconName::RotateCcw)
        .size(ButtonSize::Sm)
        .working(held.resetting())
        .on_confirm(move |_, cx| page.update(cx, |page, cx| page.reset(forget_connection, cx)))
    };

    Section::new(words.reset_title)
        .child(
            Panel::new().inset(Inset::Lg).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        div()
                            .text_control()
                            .text_color(colors.ink_2)
                            .child(words.reset_consequence),
                    )
                    .child(forget)
                    .child(div().child(confirm))
                    .children(
                        held.reset_problem
                            .as_ref()
                            .map(|problem| notice("backup-reset-refused", problem, cx).bare()),
                    ),
            ),
        )
        .into_any_element()
}
