//! Electron's `BackupConnectionCard`: the bucket this computer holds, or the form that connects one.

use std::rc::Rc;

use gpui::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription,
    Window, div,
};
use ui::{Button, ButtonSize, ConfirmButton, Fact, FactList, IconName, SkeletonRows};

use crate::i18n::t;
use crate::views::backups::connect::{fingerprint, storage_of};
use crate::views::backups::connection::{BackupConnection, Held};
use crate::views::backups::destination::{ConnectionForm, FormEnds};
use crate::views::backups::problem::notice;
use crate::views::backups::store::BACKUP_MODULE;
use crate::views::catalog::manifest::Module;
use crate::views::config::draft::{DraftState, ModuleDraft};
use crate::views::scaffold::refused;

/// `core.backup` as the server's catalogue describes it: the bucket's fields are weighed against it.
enum Manifest {
    Known(Box<Module>),
    Read(Entity<ModuleDraft>),
}

pub struct BackupCard {
    connection: Entity<BackupConnection>,
    manifest: Manifest,
    form: Option<Entity<ConnectionForm>>,
    _observed: Vec<Subscription>,
}

impl BackupCard {
    /// Inside a configuration, whose catalogue already describes `core.backup`.
    pub fn with_module(module: Module, cx: &mut Context<Self>) -> Self {
        Self::over(Manifest::Known(Box::new(module)), cx)
    }

    /// Before any configuration: the server's catalogue is read for it.
    pub fn for_server(server: &str, cx: &mut Context<Self>) -> Self {
        let draft = ModuleDraft::open(server, BACKUP_MODULE, true, cx);
        let mut card = Self::over(Manifest::Read(draft.clone()), cx);

        card._observed
            .push(cx.observe(&draft, |_, _, cx| cx.notify()));
        card
    }

    fn over(manifest: Manifest, cx: &mut Context<Self>) -> Self {
        let connection = BackupConnection::get(cx);

        if matches!(connection.read(cx).held, Held::Reading) {
            connection.update(cx, |connection, cx| connection.read(cx));
        }

        Self {
            _observed: vec![cx.observe(&connection, |_, _, cx| cx.notify())],
            connection,
            manifest,
            form: None,
        }
    }

    fn module(&self, cx: &App) -> Option<Module> {
        match &self.manifest {
            Manifest::Known(module) => Some(Module::clone(module)),
            Manifest::Read(draft) => draft
                .read(cx)
                .answers()
                .read(cx)
                .module(BACKUP_MODULE)
                .cloned(),
        }
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(module) = self.module(cx) else {
            return;
        };
        let view = self.connection.read(cx).view().cloned();
        let card = cx.entity().downgrade();
        let closed = move |cx: &mut App| {
            let _ = card.update(cx, |card, cx| {
                card.form = None;
                cx.notify();
            });
        };
        let ends = FormEnds {
            save_label: t(cx).backups.connection_save,
            saved: Rc::new(closed.clone()),
            cancel: view
                .is_some()
                .then(|| Rc::new(closed) as Rc<dyn Fn(&mut App)>),
        };
        let connection = self.connection.clone();

        self.form = Some(cx.new(|cx| {
            ConnectionForm::new(
                connection,
                module,
                storage_of(view.as_ref()),
                view.is_some(),
                ends,
                window,
                cx,
            )
        }));
        cx.notify();
    }
}

impl Render for BackupCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.backups;
        let reading = matches!(self.connection.read(cx).held, Held::Reading);

        let state = match &self.manifest {
            Manifest::Known(_) => &DraftState::Ready,
            Manifest::Read(draft) => &draft.read(cx).state,
        };

        match state {
            DraftState::Failed(error) => {
                return refused("backup-card-refused", error, cx).into_any_element();
            }
            DraftState::Ready if !reading => {}
            DraftState::Reading | DraftState::Ready => {
                return SkeletonRows::new("backup-card-reading", words.connection_fingerprint, 2)
                    .framed(false)
                    .into_any_element();
            }
        }

        let view = self.connection.read(cx).view().cloned();

        if view.is_none() && self.form.is_none() {
            self.edit(window, cx);
        }

        if let Some(form) = &self.form {
            return form.clone().into_any_element();
        }

        let Some(view) = view else {
            return div().into_any_element();
        };
        let problem = self
            .connection
            .read(cx)
            .problem
            .as_ref()
            .map(|problem| notice("backup-card-problem", problem, cx).bare());
        let forget = self.connection.clone();

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                FactList::new()
                    .columns(2)
                    .child(Fact::token(
                        "backup-card-bucket",
                        words.field_bucket,
                        view.storage.bucket.clone(),
                    ))
                    .child(Fact::token(
                        "backup-card-endpoint",
                        words.field_endpoint,
                        view.storage.endpoint.clone(),
                    ))
                    .child(Fact::token(
                        "backup-card-prefix",
                        words.field_prefix,
                        view.storage.prefix.clone(),
                    ))
                    .child(
                        Fact::token(
                            "backup-card-fingerprint",
                            words.connection_fingerprint,
                            fingerprint(&view.recipient),
                        )
                        .detail(words.connection_fingerprint_detail),
                    ),
            )
            .children(problem)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("backup-card-edit", words.connection_edit)
                            .icon(IconName::Pencil)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|card, _, window, cx| card.edit(window, cx))),
                    )
                    .child(
                        ConfirmButton::new(
                            "backup-card-forget",
                            strings.connections.forget,
                            words.connection_forget_question,
                            strings.connections.forget_confirm,
                            strings.common.cancel,
                        )
                        .icon(IconName::Unplug)
                        .size(ButtonSize::Sm)
                        .on_confirm(move |_, cx| {
                            forget.update(cx, |connection, cx| connection.forget(cx));
                        }),
                    ),
            )
            .into_any_element()
    }
}
