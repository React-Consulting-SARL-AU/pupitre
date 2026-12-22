use contract::ProjectState;
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Render, Styled, Window, div,
    prelude::FluentBuilder,
};
use ui::scale::u;
use ui::{
    ActionBar, ActiveTheme, Button, ButtonVariant, Callout, CalloutTone, CheckLine, Fact, FactList,
    Field, Flush, IconName, Inset, Label, Panel, ScrollArea, Section, StatusDot, StatusShape,
    TextField, Tone, TypeExt, WaitingNotice,
};

use crate::i18n::{Strings, fill, t};
use crate::looks::state_word;
use crate::stores::load::Load;
use crate::stores::navigation::{Navigation, View};
use crate::stores::snapshot::Snapshot;
use crate::views::access::store::open_address;
use crate::views::install::duration::spoken;
use crate::views::project::fields::bound;
use crate::views::project::folder::{FolderField, folder_field};
use crate::views::project::process_card::{ProcessList, process_list};
use crate::views::project_add::source::{entered, source_fields, source_status};
use crate::views::project_add::store::{
    Detection, Phase, PhaseId, PhaseStatus, ProjectAdd, Run, SourceKind, Step, name_refused,
};
use crate::views::scaffold::{Screen, refused, said};

// A refusal in these phases is still fixable from the form; past them the project runs on the server.
const EDITABLE: [PhaseId; 2] = [PhaseId::Add, PhaseId::Sources];

fn phase_title(id: PhaseId, strings: &Strings) -> &'static str {
    let words = &strings.project_add;

    match id {
        PhaseId::Add => words.phase_add_title,
        PhaseId::Publish => words.phase_publish_title,
        PhaseId::Sources => words.phase_sources_title,
        PhaseId::Install => words.phase_install_title,
        PhaseId::Up => words.phase_up_title,
        PhaseId::Logs => words.phase_logs_title,
    }
}

// Each shape alone must tell the status apart: the tone only confirms it, so greys still read.
fn phase_look(status: PhaseStatus, strings: &Strings) -> (StatusShape, Tone, &'static str) {
    let words = &strings.project_add;

    match status {
        PhaseStatus::Fail => (StatusShape::Struck, Tone::Danger, words.phase_status_fail),
        PhaseStatus::Ok => (StatusShape::Filled, Tone::Ok, words.phase_status_ok),
        PhaseStatus::Pending => (
            StatusShape::Empty,
            Tone::Neutral,
            words.phase_status_pending,
        ),
        PhaseStatus::Running => (
            StatusShape::Breathing,
            Tone::Neutral,
            words.phase_status_running,
        ),
        PhaseStatus::Skip => (StatusShape::Empty, Tone::Neutral, words.phase_status_skip),
    }
}

impl Render for ProjectAdd {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let editing = self.known.ready().is_some() && matches!(self.run, Run::Idle);

        let action = match &self.run {
            Run::Done { name, .. } => {
                let (entity, name) = (cx.entity(), name.clone());

                Button::new("project-add-open", strings.project_add.panel_open)
                    .icon(IconName::ArrowRight)
                    .variant(ButtonVariant::Inverse)
                    .on_click(move |_, _, cx| {
                        let name = name.clone();

                        entity.update(cx, |form, cx| form.reset(cx));
                        Navigation::get(cx)
                            .update(cx, |navigation, cx| navigation.select(&name, cx));
                    })
            }
            Run::Idle | Run::Running | Run::Failed { .. } => {
                let entity = cx.entity();

                Button::new("project-add-cancel", strings.project_add.panel_cancel)
                    .icon(IconName::X)
                    .variant(ButtonVariant::Discreet)
                    .flush(Flush::End)
                    .disabled(matches!(self.run, Run::Running))
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |form, cx| form.reset(cx));
                        Navigation::get(cx).update(cx, |navigation, cx| {
                            navigation.go_to(View::Dashboard, cx);
                        });
                    })
            }
        };

        let mut body: Vec<AnyElement> = Vec::new();

        match &self.known {
            Load::Loading => body.push(
                WaitingNotice::new(
                    "project-add-loading",
                    strings.project_add.panel_loading_title,
                )
                .elapsed(spoken(cx))
                .into_any_element(),
            ),
            Load::Refused(error) => {
                let entity = cx.entity();

                body.push(
                    refused("project-add-refused", error, cx)
                        .retry(strings.common.retry, move |_, cx| {
                            entity.update(cx, |form, cx| form.prepare(cx));
                        })
                        .into_any_element(),
                );
            }
            Load::Ready(_) => {}
        }

        if editing {
            match self.step {
                Step::Source => body.push(self.source_step(window, cx)),
                Step::Config => body.extend(self.config_step(window, cx)),
            }
        }

        if !matches!(self.run, Run::Idle) {
            body.push(self.steps(cx));
        }

        if let Run::Failed { phase, error } = &self.run {
            let (message, fix) = said(strings, error);
            let (edit, retry) = (cx.entity(), cx.entity());
            let mut actions = div().flex().gap_2();

            if EDITABLE.contains(phase) {
                actions = actions.child(
                    Button::new("project-add-edit", strings.project_add.panel_edit)
                        .icon(IconName::PencilLine)
                        .variant(ButtonVariant::Discreet)
                        .on_click(move |_, _, cx| edit.update(cx, |form, cx| form.park(cx))),
                );
            }

            body.push(
                Callout::new(CalloutTone::Danger, message)
                    .fix(fix)
                    .action(
                        actions.child(
                            Button::new("project-add-retry", strings.common.retry)
                                .icon(IconName::RefreshCw)
                                .on_click(move |_, _, cx| {
                                    retry.update(cx, |form, cx| form.retry(cx))
                                }),
                        ),
                    )
                    .into_any_element(),
            );
        }

        if let Run::Done { name, state, url } = &self.run {
            body.push(self.outcome(name, *state, url.as_deref(), cx));
        }

        if !self.logs.is_empty() {
            body.push(self.journal(cx));
        }

        let footer = editing.then(|| self.footer(cx));

        Screen::new("project-add", strings.project_add.panel_title)
            .eyebrow(strings.project.header_eyebrow)
            .action(action)
            .column()
            .plain()
            .children(body)
            .when_some(footer, |screen, footer| screen.footer(footer))
    }
}

impl ProjectAdd {
    fn declared_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let strings = t(cx);
        let declared = self.declared()?;
        let entity = cx.entity();
        let name = declared.name.clone();

        Some(
            Callout::new(
                CalloutTone::Warn,
                fill(
                    strings.project_add.form_already_declared,
                    &[("name", &declared.name)],
                ),
            )
            .bare()
            .action(
                Button::new("project-add-declared", strings.project_add.panel_open)
                    .icon(IconName::ArrowRight)
                    .on_click(move |_, _, cx| {
                        let name = name.clone();

                        entity.update(cx, |form, cx| form.reset(cx));
                        Navigation::get(cx)
                            .update(cx, |navigation, cx| navigation.select(&name, cx));
                    }),
            )
            .into_any_element(),
        )
    }

    fn source_step(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let strings = t(cx);
        let failed = match &self.detection {
            Detection::Failed { error, .. } => {
                let (message, fix) = said(strings, error);

                Some(Callout::new(CalloutTone::Danger, message).fix(fix).bare())
            }
            Detection::Idle | Detection::Reading { .. } | Detection::Read { .. } => None,
        };

        Section::new(strings.project_add.section_source)
            .child(
                Panel::new().inset(Inset::Lg).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_6()
                        .child(source_fields(self, window, cx))
                        .children(source_status(self, cx))
                        .children(failed)
                        .children(self.declared_notice(cx)),
                ),
            )
            .into_any_element()
    }

    fn config_step(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let strings = t(cx);
        let words = &strings.project_add;
        let branch = self.draft.branch.trim();

        let facts = match self.draft.kind {
            SourceKind::Dir => {
                FactList::new().child(Fact::new(words.summary_dir, self.draft.source.clone()))
            }
            SourceKind::Github | SourceKind::Git => FactList::new()
                .child(Fact::new(words.summary_repo, self.draft.source.clone()))
                .child(Fact::new(
                    words.form_branch_label,
                    if branch.is_empty() {
                        words.summary_default_branch.to_owned()
                    } else {
                        branch.to_owned()
                    },
                )),
        };

        let change = {
            let entity = cx.entity();

            Button::new("project-add-edit-source", words.form_edit_source)
                .icon(IconName::PencilLine)
                .size(ui::ButtonSize::Sm)
                .variant(ButtonVariant::Discreet)
                .flush(Flush::End)
                .on_click(move |_, _, cx| entity.update(cx, |form, cx| form.edit_source(cx)))
        };

        let summary = Section::new(words.section_source).action(change).child(
            Panel::new().inset(Inset::Lg).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(facts)
                    .children(source_status(self, cx)),
            ),
        );

        let typed = cx.entity();
        let name = bound(
            "project-add-name",
            &self.draft.name,
            words.form_name_placeholder,
            window,
            cx,
            move |value, cx| typed.update(cx, |form, cx| form.set_name(value, cx)),
        );
        let refused = name_refused(&self.draft.name);
        let help = if self.draft.dir.is_empty() {
            words.form_name_help.to_owned()
        } else {
            fill(words.form_folder_help, &[("dir", &self.draft.dir)])
        };
        let mut name_field = Field::new(
            words.form_name_label,
            div()
                .max_w(u(384.))
                .child(TextField::line(&name).wrong(refused).on_submit(entered(cx))),
        )
        .required(true);

        name_field = if refused {
            name_field.problem(Some(words.form_name_problem))
        } else {
            name_field.help(help)
        };

        let folder = (self.draft.kind != SourceKind::Dir).then(|| {
            let typed = cx.entity();
            let folders = self.folders();

            folder_field(
                FolderField {
                    key: "project-add-folder",
                    value: &self.draft.folder,
                    folders: &folders,
                    problem: self.folder_problem(),
                    open: true,
                },
                window,
                cx,
                move |value, cx| typed.update(cx, |form, cx| form.set_folder(value, cx)),
            )
        });

        let project = Section::new(words.section_project).child(
            Panel::new().inset(Inset::Lg).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .child(name_field)
                    .children(folder)
                    .children(self.declared_notice(cx)),
            ),
        );

        let count = self.draft.processes.len();
        let processes = self.draft.processes.clone();
        let exposure = self.exposure.clone();
        let placeholder = self.draft.name.clone();
        let list = process_list(
            &cx.entity(),
            ProcessList {
                scope: "add",
                processes: &processes,
                problems: (0..count)
                    .map(|index| self.process_problem(index))
                    .collect(),
                row_problems: (0..count).map(|index| self.row_problems(index)).collect(),
                span_problems: self
                    .spans()
                    .then(|| (0..count).map(|index| self.span_problem(index)).collect()),
                exposure: exposure.as_ref(),
                placeholder: &placeholder,
                folded: false,
            },
            window,
            cx,
        );

        let check = |id: &'static str,
                     label: &'static str,
                     detail: &'static str,
                     checked: bool,
                     set: fn(&mut Self, bool, &mut Context<Self>),
                     cx: &mut Context<Self>| {
            let entity = cx.entity();

            CheckLine::new(id, label, checked)
                .detail(detail)
                .on_change(move |value, _, cx| {
                    entity.update(cx, |form, cx| set(form, value, cx));
                })
        };

        let start = Section::new(words.section_start).child(
            Panel::new().inset(Inset::Lg).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(check(
                        "project-add-start",
                        words.form_start_now_label,
                        words.form_start_now_detail,
                        self.draft.start_now,
                        Self::set_start_now,
                        cx,
                    ))
                    .child(check(
                        "project-add-boot",
                        words.form_boot_label,
                        words.form_boot_detail,
                        self.draft.boot,
                        Self::set_boot,
                        cx,
                    )),
            ),
        );

        vec![
            summary.into_any_element(),
            project.into_any_element(),
            list,
            start.into_any_element(),
        ]
    }

    fn footer(&self, cx: &mut Context<Self>) -> ActionBar {
        let words = &t(cx).project_add;

        if self.step == Step::Config {
            let entity = cx.entity();

            return ActionBar::new().child(
                Button::new("project-add-submit", words.form_submit)
                    .icon(IconName::FolderPlus)
                    .variant(ButtonVariant::Inverse)
                    .disabled(!self.ready())
                    .on_click(move |_, _, cx| entity.update(cx, |form, cx| form.launch(cx))),
            );
        }

        let readable = !self.draft.source.trim().is_empty() && self.declared().is_none();
        let reading = matches!(self.detection, Detection::Reading { .. });
        let skip = matches!(self.detection, Detection::Failed { .. }).then(|| {
            let entity = cx.entity();

            Button::new("project-add-skip", words.form_skip_reading)
                .variant(ButtonVariant::Discreet)
                .on_click(move |_, _, cx| entity.update(cx, |form, cx| form.skip_reading(cx)))
        });
        let entity = cx.entity();

        ActionBar::new().children(skip).child(
            Button::new(
                "project-add-read",
                if self.draft.kind == SourceKind::Dir {
                    words.form_read_dir
                } else {
                    words.form_read_repo
                },
            )
            .icon(IconName::ScanSearch)
            .variant(ButtonVariant::Inverse)
            .disabled(!readable)
            .loading(reading)
            .on_click(move |_, _, cx| entity.update(cx, |form, cx| form.detect(cx))),
        )
    }

    /// Enter in a field sends the step: the reading of the source, or the addition itself.
    pub(super) fn submit(&mut self, cx: &mut Context<Self>) {
        match self.step {
            Step::Config if self.ready() => self.launch(cx),
            Step::Source
                if !self.draft.source.trim().is_empty()
                    && self.declared().is_none()
                    && !matches!(self.detection, Detection::Reading { .. }) =>
            {
                self.detect(cx);
            }
            Step::Config | Step::Source => {}
        }
    }

    fn steps(&self, cx: &Context<Self>) -> AnyElement {
        let strings = t(cx);
        let colors = cx.theme().colors;

        let rows = self.phases.iter().enumerate().map(|(index, phase)| {
            let Phase {
                id,
                status,
                detail,
                warnings,
            } = phase;
            let (shape, tone, label) = phase_look(*status, strings);

            div()
                .flex()
                .items_start()
                .gap_3()
                .px_4()
                .py_3()
                .when(index > 0, |row| row.border_t_1().border_color(colors.line))
                .child(div().pt(u(4.)).child(StatusDot::new(shape, tone)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_color(if *status == PhaseStatus::Pending {
                                    colors.ink_3
                                } else {
                                    colors.ink
                                })
                                .child(phase_title(*id, strings)),
                        )
                        .children(detail.clone().map(|detail| {
                            div()
                                .mt(u(2.))
                                .font_data()
                                .text_small()
                                .text_color(colors.ink_3)
                                .child(detail)
                        }))
                        .children(warnings.iter().map(|warning| {
                            div()
                                .mt_1()
                                .text_small()
                                .text_color(colors.warn)
                                .child(fill(
                                    strings.project_add.phase_warning,
                                    &[("warning", warning)],
                                ))
                        })),
                )
                .child(div().flex_none().pt(u(2.)).child(Label::new(label)))
        });

        Panel::new()
            .inset(Inset::None)
            .child(div().flex().flex_col().children(rows))
            .into_any_element()
    }

    fn outcome(
        &self,
        name: &str,
        recorded: ProjectState,
        url: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let strings = t(cx);
        let colors = cx.theme().colors;
        // Follow the machine: a server still binding its port at start is online on the next read.
        let state = Snapshot::get(cx)
            .read(cx)
            .project(Some(&self.server), name)
            .map_or(recorded, |project| project.state);
        let shape = match state {
            ProjectState::Partial | ProjectState::Starting => StatusShape::Breathing,
            _ => StatusShape::Filled,
        };
        let address = url.filter(|url| url.starts_with("https://")).map(|url| {
            let url = url.to_owned();

            Button::new("project-add-outcome-open", strings.project_add.outcome_open)
                .icon(IconName::ExternalLink)
                .on_click(move |_, _, cx| open_address(&url, cx))
        });

        Panel::new()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_3()
                            .min_w_0()
                            .child(
                                div().pt_1().child(
                                    StatusDot::new(
                                        shape,
                                        if state == ProjectState::Online {
                                            Tone::Ok
                                        } else {
                                            Tone::Neutral
                                        },
                                    )
                                    .size(12.),
                                ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .gap_1()
                                            .text_color(colors.ink)
                                            .child(div().font_data().child(name.to_owned()))
                                            .child(state_word(strings, state)),
                                    )
                                    .child(
                                        div()
                                            .mt_1()
                                            .font_data()
                                            .text_small()
                                            .text_color(colors.ink_3)
                                            .child(url.map_or_else(
                                                || {
                                                    strings
                                                        .project_add
                                                        .outcome_unknown_address
                                                        .to_owned()
                                                },
                                                str::to_owned,
                                            )),
                                    ),
                            ),
                    )
                    .children(address),
            )
            .into_any_element()
    }

    fn journal(&self, cx: &Context<Self>) -> AnyElement {
        let strings = t(cx);
        let colors = cx.theme().colors;

        Panel::new()
            .inset(Inset::None)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py(u(10.))
                    .child(Label::new(strings.project_add.journal_title))
                    .child(
                        div()
                            .font_data()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(fill(
                                strings.project_add.journal_lines,
                                &[("count", &self.logs.len().to_string())],
                            )),
                    ),
            )
            .child(
                div()
                    .h(u(288.))
                    .border_t_1()
                    .border_color(colors.line)
                    .bg(colors.sunken)
                    .child(
                        ScrollArea::new("project-add-journal").child(
                            div()
                                .px_4()
                                .py_3()
                                .font_data()
                                .text_small()
                                .text_color(colors.ink_2)
                                .children(self.logs.iter().map(|line| div().child(line.clone()))),
                        ),
                    ),
            )
            .into_any_element()
    }
}
