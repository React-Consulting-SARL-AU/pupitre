use gpui::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Window, div, prelude::FluentBuilder, relative,
};
use gpui_base::input::InputState;
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, CheckLine, Dialog,
    DialogWidth, ErrorNotice, Field, FieldText, IconName, RadioGroup, RadioOption, TextField,
    TypeExt,
};

use crate::i18n::{fill, t};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::access::store::{
    Access, AccessKey, CREATE, CopyForm, Gesture, hostnames_opened_by,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Project,
    All,
    Chosen,
}

impl Scope {
    fn value(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::All => "all",
            Self::Chosen => "chosen",
        }
    }
}

/// Electron's `AccessKeyCreateDialog`: a name and a scope, then the key, shown once, to copy.
pub struct CreateKey {
    store: Entity<Access>,
    /// The project the dialog was opened from; `None` on the server's page.
    project: Option<String>,
    open: bool,
    name: Entity<InputState>,
    scope: Scope,
    chosen: Vec<String>,
    created: Option<AccessKey>,
}

/// What the last copy of this key did, said under it.
pub fn copied(gesture: &Gesture, id: &str, cx: &App) -> Option<AnyElement> {
    let strings = t(cx);
    let words = &strings.access;

    match gesture {
        Gesture::Copied { id: copied, form } if copied == id => {
            let said = match form {
                CopyForm::Link => words.key_copied_link,
                CopyForm::Header => words.key_copied_header,
                CopyForm::Key => words.key_copied_key,
            };

            Some(Callout::new(CalloutTone::Ok, said).into_any_element())
        }
        Gesture::Failed {
            id: Some(failed),
            problem,
        } if failed == id => {
            let (message, fix) = problem.worded(strings);

            Some(
                ErrorNotice::new("access-refused", message)
                    .fix(fix)
                    .into_any_element(),
            )
        }
        _ => None,
    }
}

impl CreateKey {
    pub fn new(project: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let words = &t(cx).access;
        let name =
            cx.new(|cx| InputState::new(window, cx).placeholder(words.create_name_placeholder));
        let store = Access::get(cx);

        Self {
            store,
            scope: if project.is_some() {
                Scope::Project
            } else {
                Scope::All
            },
            project,
            open: false,
            name,
            chosen: Vec::new(),
            created: None,
        }
    }

    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name
            .update(cx, |name, cx| name.set_value(String::new(), window, cx));
        self.scope = if self.project.is_some() {
            Scope::Project
        } else {
            Scope::All
        };
        self.chosen.clear();
        self.created = None;
        self.open = true;
        self.store.update(cx, |store, cx| store.settle(cx));
        self.name.update(cx, |name, cx| name.focus(window, cx));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.store.update(cx, |store, cx| store.settle(cx));
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    fn closer(&self, cx: &mut Context<Self>) -> impl Fn(&mut Window, &mut App) + 'static {
        let dialog = cx.entity();

        move |_, cx| dialog.update(cx, |dialog, cx| dialog.close(cx))
    }

    fn wanted(&self) -> Option<Vec<String>> {
        match (self.scope, &self.project) {
            (Scope::All, _) => None,
            (Scope::Project, Some(project)) => Some(vec![project.clone()]),
            _ => Some(self.chosen.clone()),
        }
    }

    fn ready(&self, cx: &App) -> bool {
        !self.name.read(cx).value().trim().is_empty()
            && self.wanted().is_none_or(|projects| !projects.is_empty())
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }

        let name = self.name.read(cx).value().to_string();
        let projects = self.wanted();
        let dialog = cx.entity().downgrade();

        self.store.update(cx, |store, cx| {
            store.create(
                &name,
                projects,
                move |key, cx| {
                    let _ = dialog.update(cx, |dialog, cx| {
                        dialog.created = key.or(dialog.created.take());
                        cx.notify();
                    });
                },
                cx,
            );
        });
    }

    fn projects(&self, cx: &App) -> Vec<contract::Project> {
        let server = Servers::get(cx).read(cx).active().map(str::to_owned);

        Snapshot::get(cx)
            .read(cx)
            .projects(server.as_deref())
            .to_vec()
    }

    fn done(&self, key: &AccessKey, cx: &mut Context<Self>) -> AnyElement {
        let strings = t(cx);
        let words = &strings.access;
        let colors = cx.theme().colors;
        let gesture = self.store.read(cx).gesture.clone();
        let link = hostnames_opened_by(key, &self.projects(cx))
            .into_iter()
            .next();
        let copy = |form: CopyForm, hostname: Option<String>, label: String, icon: IconName| {
            let store = self.store.clone();
            let id = key.id.clone();

            Button::new(
                SharedString::from(format!("access-created-copy-{form:?}")),
                label,
            )
            .icon(icon)
            .size(ButtonSize::Sm)
            .on_click(move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.copy(&id, form, hostname.as_deref(), cx)
                });
            })
        };

        Dialog::new(
            "access-created",
            fill(words.create_done, &[("name", &key.name)]),
            true,
        )
        .on_close(self.closer(cx))
        .action(
            Button::new("access-created-close", words.create_close)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Inverse)
                .on_click(cx.listener(|dialog, _, _, cx| dialog.close(cx))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_5()
                .child(
                    div()
                        .text_small()
                        .line_height(relative(1.625))
                        .text_color(colors.ink_3)
                        .child(words.create_done_detail),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .children(link.map(|hostname| {
                            copy(
                                CopyForm::Link,
                                Some(hostname.clone()),
                                fill(words.key_copy_link, &[("hostname", &hostname)]),
                                IconName::Link,
                            )
                        }))
                        .child(copy(
                            CopyForm::Header,
                            None,
                            words.key_copy_header.to_owned(),
                            IconName::Type,
                        ))
                        .child(copy(
                            CopyForm::Key,
                            None,
                            words.key_copy_key.to_owned(),
                            IconName::Copy,
                        )),
                )
                .children(copied(&gesture, &key.id, cx)),
        )
        .into_any_element()
    }

    fn form(&self, cx: &mut Context<Self>) -> AnyElement {
        let strings = t(cx);
        let words = &strings.access;
        let store = self.store.read(cx);
        let creating = store.is_pending(CREATE);
        let refused = match &store.gesture {
            Gesture::Failed { id: None, problem } => Some(problem.worded(strings)),
            _ => None,
        };
        let ready = self.ready(cx);
        let entity = cx.entity();
        let name = TextField::line(&self.name)
            .text(FieldText::Prose)
            .on_submit(move |_, cx| entity.update(cx, |dialog, cx| dialog.create(cx)));
        let mut scope = RadioGroup::new("access-scope", words.create_scope, self.scope.value());

        if let Some(project) = &self.project {
            scope = scope.option(RadioOption::new(
                Scope::Project.value(),
                fill(words.create_scope_project, &[("name", project)]),
            ));
        }

        scope = scope.option(RadioOption::new(Scope::All.value(), words.create_scope_all));

        if self.project.is_none() {
            scope = scope.option(RadioOption::new(
                Scope::Chosen.value(),
                words.create_scope_chosen,
            ));
        }

        let scope = scope.on_change(cx.listener(|dialog, picked: &SharedString, _, cx| {
            dialog.scope = match picked.as_ref() {
                "project" => Scope::Project,
                "chosen" => Scope::Chosen,
                _ => Scope::All,
            };
            cx.notify();
        }));
        let projects =
            (self.scope == Scope::Chosen).then(|| {
                div().flex().flex_col().gap_3().pl(u(28.)).children(
                    self.projects(cx).into_iter().map(|project| {
                        let name = project.name.clone();
                        let checked = self.chosen.contains(&name);
                        let dialog = cx.entity();

                        CheckLine::new(
                            SharedString::from(format!("access-project-{name}")),
                            name.clone(),
                            checked,
                        )
                        .on_change(move |next, _, cx| {
                            dialog.update(cx, |dialog, cx| {
                                dialog.chosen.retain(|held| held != &name);

                                if next {
                                    dialog.chosen.push(name.clone());
                                }

                                cx.notify();
                            });
                        })
                    }),
                )
            });

        Dialog::new("access-create", words.create_title, true)
            .width(DialogWidth::Wide)
            .on_close(self.closer(cx))
            .action(
                Button::new("access-create-cancel", words.create_cancel)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Discreet)
                    .on_click(cx.listener(|dialog, _, _, cx| dialog.close(cx))),
            )
            .action(
                Button::new("access-create-submit", words.create_submit)
                    .icon(IconName::KeyRound)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Inverse)
                    .disabled(!ready)
                    .loading(creating)
                    .on_click(cx.listener(|dialog, _, _, cx| dialog.create(cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .child(
                        Field::new(words.create_name, name)
                            .required(true)
                            .help(words.create_name_help),
                    )
                    .child(Field::new(words.create_scope, scope))
                    .children(projects)
                    .when_some(refused, |body, (message, fix)| {
                        body.child(ErrorNotice::new("access-create-refused", message).fix(fix))
                    }),
            )
            .into_any_element()
    }
}

impl Render for CreateKey {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }

        match self.created.clone() {
            Some(key) => self.done(&key, cx),
            None => self.form(cx),
        }
    }
}
