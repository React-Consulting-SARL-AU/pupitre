//! Electron's `BackupsSetup`: the bucket proven, the identity settled, the schedule and the contents chosen, then
//! `core.backup` installed with them.

use data::backup::BackupConnectionInput;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::FluentBuilder, px,
};
use gpui_base::input::{InputEvent, InputState};
use serde_json::Value;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, CheckLine, Fact,
    FactList, Icon, IconName, Inset, Link, Panel, Section, TypeExt,
};

use crate::i18n::{fill, locale, t};
use crate::views::backups::connect::{fingerprint, storage_of};
use crate::views::backups::connection::{BackupConnection, Identity};
use crate::views::backups::phrase::{PhraseForm, identity_choice};
use crate::views::backups::problem::notice;
use crate::views::backups::setup_fields::{Frequency, content_fields, frequency_fields, number_of};
use crate::views::backups::storage_form::StorageForm;
use crate::views::backups::store::BackupsPage;
use crate::views::catalog::manifest::Module;
use crate::views::catalog::validate::Problem as FieldProblem;
use crate::views::config::draft::ModuleDraft;
use crate::views::config::problem::{problem_text, stray_problems};
use crate::views::install::store::InstallState;
use crate::views::scaffold::refused;

pub const FREQUENCY_FIELDS: [&str; 3] = ["interval_hours", "hour", "keep"];

pub const CONTENT_FIELDS: [&str; 7] = [
    "databases",
    "projects",
    "projects_env_only",
    "home",
    "extra_paths",
    "exclude_projects",
    "exclude_databases",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Bucket,
    Passphrase,
    Frequency,
    Content,
}

impl Step {
    const ALL: [Self; 4] = [
        Self::Bucket,
        Self::Passphrase,
        Self::Frequency,
        Self::Content,
    ];

    fn index(self) -> usize {
        Self::ALL.iter().position(|one| *one == self).unwrap_or(0)
    }

    fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Frequency => &FREQUENCY_FIELDS,
            Self::Content => &CONTENT_FIELDS,
            Self::Bucket | Self::Passphrase => &[],
        }
    }

    /// Every other field is the bucket's, filled from the connection.
    fn of_field(field: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|step| step.fields().contains(&field))
            .unwrap_or(Self::Bucket)
    }
}

pub struct Setup {
    page: Entity<BackupsPage>,
    connection: Entity<BackupConnection>,
    module: Module,
    step: Step,
    editing: bool,
    renewing: bool,
    attempted: bool,
    run_first: bool,
    custom: bool,
    storage: Entity<StorageForm>,
    phrase: Entity<PhraseForm>,
    hours: Entity<InputState>,
    keep: Entity<InputState>,
    _observed: Vec<Subscription>,
}

fn number_input(value: u64, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| {
        let mut state = InputState::new(window, cx);

        state.set_value(value.to_string(), window, cx);
        state
    })
}

impl Setup {
    /// Made while the page draws: what it needs of the page is handed over, never read from it.
    pub fn new(
        page: Entity<BackupsPage>,
        connection: Entity<BackupConnection>,
        draft: Entity<ModuleDraft>,
        module: Module,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let held = connection.read(cx).view().cloned();
        let storage = cx.new(|cx| {
            StorageForm::new(
                module.clone(),
                &storage_of(held.as_ref()),
                held.is_some(),
                window,
                cx,
            )
        });
        let phrase = cx.new(|cx| PhraseForm::new(window, cx));
        let value = |key: &str, cx: &App| number_of(draft.read(cx).value(key, cx), 0);
        let hours = number_input(value("interval_hours", cx), window, cx);
        let keep = number_input(value("keep", cx), window, cx);
        let mut observed = vec![
            cx.observe(&connection, |_, _, cx| cx.notify()),
            cx.observe(&page, |setup: &mut Self, _, cx| setup.after_apply(cx)),
            cx.observe(&storage, |_, _, cx| cx.notify()),
            cx.observe(&phrase, |_, _, cx| cx.notify()),
        ];

        for (state, key) in [(&hours, "interval_hours"), (&keep, "keep")] {
            let draft = draft.clone();

            observed.push(
                cx.subscribe(state, move |_, state, event: &InputEvent, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }

                    let typed = state.read(cx).value().trim().to_owned();

                    if let Ok(number) = typed.parse::<u64>() {
                        draft.update(cx, |draft, cx| {
                            draft.set_value(key, Value::from(number), cx)
                        });
                    }
                }),
            );
        }

        Self {
            page,
            connection,
            module,
            step: Step::Bucket,
            editing: false,
            renewing: false,
            attempted: false,
            run_first: true,
            custom: false,
            storage,
            phrase,
            hours,
            keep,
            _observed: observed,
        }
    }

    fn uses_held(&self, cx: &App) -> bool {
        self.connection.read(cx).view().is_some() && !self.editing
    }

    fn adoptable(&self, cx: &App) -> bool {
        matches!(self.connection.read(cx).identity, Identity::Read(Some(_)))
    }

    fn asks_passphrase(&self, cx: &App) -> bool {
        let connection = self.connection.read(cx);

        self.renewing
            || (connection.view().is_none()
                && connection.identity != Identity::Reading
                && !self.adoptable(cx))
    }

    fn saves_connection(&self, cx: &App) -> bool {
        !self.uses_held(cx) || self.renewing
    }

    fn problems(&self, cx: &App) -> Vec<FieldProblem> {
        let page = self.page.read(cx);
        let answers = page.draft.read(cx).answers().read(cx);

        if self.attempted {
            answers.problems()
        } else {
            answers.shown()
        }
    }

    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        self.connection
            .update(cx, |connection, cx| connection.dismiss(cx));
        self.attempted = false;
        self.step = step;
        cx.notify();
    }

    fn edit_bucket(&mut self, editing: bool, cx: &mut Context<Self>) {
        self.editing = editing;
        cx.notify();
    }

    fn input(&self, passphrase: Option<String>, cx: &App) -> BackupConnectionInput {
        let storage_form = self.storage.read(cx);
        let storage = if self.uses_held(cx) {
            storage_of(self.connection.read(cx).view())
        } else {
            storage_form.storage(cx)
        };

        BackupConnectionInput {
            storage,
            secret_access_key: storage_form.secret(cx),
            passphrase,
        }
    }

    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.step {
            Step::Bucket => self.leave_bucket(cx),
            Step::Passphrase => self.leave_passphrase(window, cx),
            Step::Frequency => self.leave_frequency(cx),
            Step::Content => self
                .page
                .update(cx, |page, cx| page.activate(self.run_first, cx)),
        }
    }

    fn leave_bucket(&mut self, cx: &mut Context<Self>) {
        if self.uses_held(cx) {
            return self.go(Step::Passphrase, cx);
        }

        self.storage.update(cx, |form, cx| {
            form.attempted = true;
            cx.notify();
        });

        if !self.storage.read(cx).ready(cx) {
            return;
        }

        let input = self.input(None, cx);
        let module = self.module.clone();
        let setup = cx.entity().downgrade();

        self.connection.update(cx, |connection, cx| {
            connection.probe(input, module, cx, move |cx| {
                let _ = setup.update(cx, |setup, cx| setup.go(Step::Passphrase, cx));
            });
        });
    }

    fn leave_passphrase(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.saves_connection(cx) {
            return self.go(Step::Frequency, cx);
        }

        let asks = self.asks_passphrase(cx);

        self.attempted = true;
        self.phrase.update(cx, |form, cx| {
            form.attempted = true;
            cx.notify();
        });

        if asks && !self.phrase.read(cx).ready(cx) {
            return;
        }

        let passphrase = asks.then(|| self.phrase.read(cx).passphrase(cx));
        let input = self.input(passphrase, cx);
        let module = self.module.clone();
        let setup = cx.entity().downgrade();
        let window_handle = window.window_handle();

        self.connection.update(cx, |connection, cx| {
            connection.save(input, module, cx, move |cx| {
                let _ = window_handle.update(cx, |_, window, cx| {
                    let _ = setup.update(cx, |setup, cx| setup.kept(window, cx));
                });
            });
        });
    }

    /// What was typed is let go once kept: the secret key and the passphrase never outlive the save.
    fn kept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.storage
            .update(cx, |form, cx| form.clear_secret(window, cx));
        self.phrase.update(cx, |form, cx| form.clear(window, cx));
        self.renewing = false;
        self.editing = false;
        self.go(Step::Frequency, cx);
    }

    fn leave_frequency(&mut self, cx: &mut Context<Self>) {
        let refused = self
            .page
            .read(cx)
            .draft
            .read(cx)
            .answers()
            .read(cx)
            .problems()
            .iter()
            .any(|problem| FREQUENCY_FIELDS.contains(&problem.field.as_str()));

        if refused {
            self.attempted = true;
            cx.notify();
            return;
        }

        self.go(Step::Content, cx);
    }

    /// A refused Turn on brings the reader back to the step of its first refused field.
    fn after_apply(&mut self, cx: &mut Context<Self>) {
        let page = self.page.read(cx);
        let failed = !page.applying()
            && matches!(
                page.draft.read(cx).run().read(cx).state,
                InstallState::Failed { .. }
            );
        let first = page
            .draft
            .read(cx)
            .answers()
            .read(cx)
            .shown()
            .into_iter()
            .next();

        if self.step == Step::Content
            && let Some(problem) = first.filter(|_| !failed)
        {
            let step = Step::of_field(&problem.field);

            if step != self.step && !page.applying() {
                self.step = step;
                self.attempted = true;
            }
        }

        cx.notify();
    }

    fn problem_of(&self, cx: &App) -> impl Fn(&str) -> Option<String> + use<> {
        let problems = self.problems(cx);
        let locale = locale(cx);

        move |key: &str| {
            problems
                .iter()
                .find(|problem| problem.field == key)
                .map(|problem| problem_text(locale, problem))
        }
    }
}

fn progress(current: Step, setup: &Entity<Setup>, cx: &App) -> impl IntoElement {
    let words = &t(cx).backups;
    let colors = cx.theme().colors;
    let here = current.index();
    let label = |step: Step| match step {
        Step::Bucket => words.setup_step_bucket,
        Step::Passphrase => words.setup_step_passphrase,
        Step::Frequency => words.setup_step_frequency,
        Step::Content => words.setup_step_content,
    };

    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_2()
        .gap_y_3()
        .px_6()
        .py_4()
        .border_b_1()
        .border_color(colors.line)
        .children(Step::ALL.into_iter().enumerate().map(|(index, step)| {
            let done = index < here;
            let now = index == here;
            let (border, fill, ink) = if done {
                (colors.inverse, Some(colors.inverse), colors.inverse_ink)
            } else if now {
                (colors.ink, None, colors.ink)
            } else {
                (colors.line, None, colors.ink_4)
            };
            let mark = div()
                .flex()
                .flex_none()
                .size(px(24.))
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(border)
                .when_some(fill, |mark, fill| mark.bg(fill))
                .font_data()
                .text_caption()
                .text_color(ink)
                .map(|mark| {
                    if done {
                        mark.child(Icon::new(IconName::Check, ink).size(12.))
                    } else {
                        mark.child((index + 1).to_string())
                    }
                });
            let name = div()
                .text_control()
                .when(now, |name| name.font_weight(FontWeight::MEDIUM))
                .text_color(if now { colors.ink } else { colors.ink_3 })
                .child(label(step));
            let item = div()
                .id(("backup-setup-step", index))
                .flex()
                .items_center()
                .gap_2()
                .py(px(2.))
                .child(mark)
                .child(name)
                .when(done, |item| {
                    let setup = setup.clone();

                    item.cursor_pointer()
                        .on_click(move |_, _, cx| setup.update(cx, |setup, cx| setup.go(step, cx)))
                });

            div().flex().items_center().gap_2().child(item).when(
                index + 1 < Step::ALL.len(),
                |line| {
                    line.child(div().h(px(1.)).w(px(24.)).bg(if done {
                        colors.ink_3
                    } else {
                        colors.line
                    }))
                },
            )
        }))
}

/// The Apply's run under the form: its modules while it works, then why it stopped.
pub fn apply_outcome(page: &BackupsPage, cx: &App) -> Option<AnyElement> {
    let draft = page.draft.read(cx);
    let run = draft.run().read(cx);
    let name_of = |id: &str| page.name_of(id, cx);
    let mut shown: Vec<AnyElement> = Vec::new();

    if let InstallState::Failed { error, .. } = &run.state {
        shown.push(refused("backup-apply-refused", error, cx).into_any_element());
    }

    if !run.modules.is_empty() && !matches!(run.state, InstallState::Idle) {
        shown.push(crate::views::backups::restore_view::progress(
            &run.modules,
            crate::views::install::status::Wording::Install,
            &name_of,
            cx,
        ));
    }

    (!shown.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(shown)
            .into_any_element()
    })
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.backups;
        let colors = cx.theme().colors;
        let entity = cx.entity();
        let page = self.page.read(cx);
        let connection = self.connection.read(cx);
        let view = connection.view().cloned();
        let busy = page.applying() || connection.busy();
        let mut body: Vec<AnyElement> = Vec::new();

        match self.step {
            Step::Bucket if self.uses_held(cx) => {
                let held = storage_of(view.as_ref());
                let other = cx.listener(|setup, _, _, cx| setup.edit_bucket(true, cx));

                body.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap_5()
                        .child(
                            div()
                                .text_color(colors.ink_2)
                                .child(words.setup_bucket_held),
                        )
                        .child(
                            FactList::new()
                                .columns(3)
                                .child(Fact::new(words.field_bucket, held.bucket))
                                .child(Fact::new(words.field_endpoint, held.endpoint))
                                .child(Fact::new(words.field_prefix, held.prefix)),
                        )
                        .child(
                            div().child(
                                Button::new("backup-setup-other", words.setup_bucket_other)
                                    .icon(IconName::ArrowLeftRight)
                                    .size(ButtonSize::Sm)
                                    .on_click(other),
                            ),
                        )
                        .into_any_element(),
                );
            }
            Step::Bucket => {
                let guide = words.guide_url;

                body.push(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .text_color(colors.ink_2)
                                .child(words.setup_bucket_lead),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(Icon::new(IconName::ExternalLink, colors.ink_2).size(12.))
                                .child(
                                    Link::new("backup-guide", words.guide)
                                        .on_click(move |_, _, cx| cx.open_url(guide)),
                                ),
                        )
                        .into_any_element(),
                );
                body.push(self.storage.clone().into_any_element());

                if view.is_some() {
                    let keep = cx.listener(|setup, _, _, cx| setup.edit_bucket(false, cx));

                    body.push(
                        div()
                            .child(
                                Button::new("backup-setup-keep", words.setup_bucket_keep)
                                    .icon(IconName::Undo2)
                                    .size(ButtonSize::Sm)
                                    .variant(ButtonVariant::Discreet)
                                    .on_click(keep),
                            )
                            .into_any_element(),
                    );
                }
            }
            Step::Passphrase => {
                if let Some(view) = &view {
                    body.push(
                        div()
                            .text_color(colors.ink_2)
                            .child(fill(
                                words.setup_passphrase_held,
                                &[("fingerprint", &fingerprint(&view.recipient))],
                            ))
                            .into_any_element(),
                    );
                }

                let renew = entity.clone();

                body.extend(identity_choice(
                    view.is_some(),
                    &connection.identity,
                    self.renewing,
                    move |next, _, cx| {
                        renew.update(cx, |setup, cx| {
                            setup.renewing = next;
                            cx.notify();
                        });
                    },
                    cx,
                ));

                if self.asks_passphrase(cx) {
                    body.push(self.phrase.clone().into_any_element());
                }
            }
            Step::Frequency => {
                let problem_of = self.problem_of(cx);
                let custom = entity.clone();

                body.push(frequency_fields(
                    Frequency {
                        draft: &page.draft,
                        module: &self.module,
                        custom: self.custom,
                        hours: &self.hours,
                        keep: &self.keep,
                        problem_of: &problem_of,
                        on_custom: Box::new(move |next, cx| {
                            custom.update(cx, |setup, cx| {
                                setup.custom = next;
                                cx.notify();
                            });
                        }),
                    },
                    window,
                    cx,
                ));
            }
            Step::Content => {
                let problem_of = self.problem_of(cx);
                let retry = self.page.clone();

                body.push(content_fields(
                    &page.draft,
                    &self.module,
                    &page.contents,
                    &problem_of,
                    move |cx| retry.update(cx, |page, cx| page.read_contents(cx)),
                    cx,
                ));

                if page.docker(cx) {
                    body.push(
                        Callout::new(CalloutTone::Warn, words.status_docker).into_any_element(),
                    );
                }

                let first = entity.clone();

                body.push(
                    div()
                        .border_t_1()
                        .border_color(colors.line)
                        .pt_5()
                        .child(
                            CheckLine::new(
                                "backup-run-first",
                                words.setup_run_first,
                                self.run_first,
                            )
                            .on_change(move |next, _, cx| {
                                first.update(cx, |setup, cx| {
                                    setup.run_first = next;
                                    cx.notify();
                                });
                            }),
                        )
                        .into_any_element(),
                );
            }
        }

        if let Some(problem) = &connection.problem {
            body.push(
                notice("backup-setup-refused", problem, cx)
                    .bare()
                    .into_any_element(),
            );
        }

        let drawn: Vec<String> = FREQUENCY_FIELDS
            .iter()
            .chain(CONTENT_FIELDS.iter())
            .map(|key| (*key).to_owned())
            .collect();
        // The bucket step itself answers the connection: it is no stray refusal.
        let weighed: Vec<FieldProblem> = self
            .problems(cx)
            .into_iter()
            .filter(|problem| problem.code != "connection")
            .collect();
        let stray = stray_problems(locale(cx), &weighed, &drawn, Some(&self.module));
        let here = self.step.index();
        let last = self.step == Step::Content;
        let back = (here > 0).then(|| {
            let previous = Step::ALL[here - 1];

            Button::new("backup-setup-back", words.setup_back)
                .icon(IconName::ArrowLeft)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Discreet)
                .disabled(busy)
                .on_click(cx.listener(move |setup, _, _, cx| setup.go(previous, cx)))
        });
        let next = Button::new(
            "backup-setup-next",
            if last {
                words.setup_activate
            } else {
                words.setup_next
            },
        )
        .icon(if last {
            IconName::ShieldCheck
        } else {
            IconName::ArrowRight
        })
        .size(ButtonSize::Sm)
        .variant(ButtonVariant::Inverse)
        .disabled(busy)
        .loading(busy)
        .on_click(cx.listener(|setup, _, window, cx| setup.next(window, cx)));
        let foot = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .px_6()
            .py_4()
            .border_t_1()
            .border_color(colors.line)
            .when(!stray.is_empty(), |foot| {
                foot.child(
                    div().flex().flex_col().flex_1().min_w_0().gap_1().children(
                        stray
                            .into_iter()
                            .map(|line| div().text_small().text_color(colors.danger).child(line)),
                    ),
                )
            })
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .children(back)
                    .child(next),
            );

        Section::new(words.setup_title)
            .child(
                Panel::new()
                    .inset(Inset::None)
                    .child(progress(self.step, &entity, cx))
                    .child(div().flex().flex_col().gap_6().p_6().children(body))
                    .child(foot),
            )
            .children(apply_outcome(page, cx))
    }
}
