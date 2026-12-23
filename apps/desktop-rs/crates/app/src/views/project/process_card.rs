use std::collections::HashSet;

use contract::naming::WebNames;
use gpui::{
    AnyElement, App, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, CheckLine, Field, FieldText, IconButton,
    IconName, Label, NumberField, Panel, Section, Select, TextField, TypeExt,
};

use crate::i18n::{fill, t};
use crate::views::project::fields::{bound, bound_number};
use crate::views::project::ports::{PortRow, RowProblem, spans_several_levels};
use crate::views::project::processes::{
    Edit, Exposure, PACKAGE_MANAGERS, PORT_SPAN_MAX, ProcessDraft, ProcessProblem, Provider,
    SpanProblem, span_range,
};
use crate::views::project::web_names::address;

/// A store that holds a process list the reader edits: the configuration tab, or the add form.
pub trait ProcessForm: 'static + Sized {
    fn edit(&mut self, edit: Edit, cx: &mut gpui::Context<Self>);
}

/// What the list shows: the drafts, what each refuses, and how the server publishes.
pub struct ProcessList<'a> {
    /// Keeps the field states of two forms apart.
    pub scope: &'static str,
    pub processes: &'a [ProcessDraft],
    pub problems: Vec<Option<ProcessProblem>>,
    pub row_problems: Vec<Vec<Option<RowProblem>>>,
    /// None for an agent that predates spans: the field stays hidden.
    pub span_problems: Option<Vec<Option<SpanProblem>>>,
    pub exposure: Option<&'a Exposure>,
    pub names: &'a WebNames,
    pub placeholder: &'a str,
    /// The processes already there when the list opened start folded.
    pub folded: bool,
    /// The agent takes a project without a process; an older one keeps at least one.
    pub bare: bool,
}

fn edit<S: ProcessForm>(form: &Entity<S>, edit: Edit) -> impl Fn(&mut App) + 'static {
    let form = form.clone();

    move |cx| {
        let edit = edit.clone();

        form.update(cx, |form, cx| form.edit(edit, cx));
    }
}

fn named(scope: &str, key: u64, field: &str) -> ElementId {
    ElementId::Name(format!("{scope}-{key}-{field}").into())
}

pub fn process_list<S: ProcessForm>(
    form: &Entity<S>,
    list: ProcessList,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let keys: HashSet<u64> = list.processes.iter().map(|draft| draft.key).collect();
    let known = window
        .use_keyed_state(
            ElementId::Name(format!("{}-known", list.scope).into()),
            cx,
            |_, _| keys,
        )
        .read(cx)
        .clone();

    let add = {
        let add = edit(form, Edit::AddProcess);

        Button::new(
            ElementId::Name(format!("{}-add-process", list.scope).into()),
            strings.project_add.processes_add,
        )
        .icon(IconName::Plus)
        .size(ButtonSize::Sm)
        .on_click(move |_, _, cx| add(cx))
    };

    let nothing = list.bare.then(|| {
        let turn = form.clone();

        Panel::new().inset(ui::Inset::Lg).child(
            CheckLine::new(
                ElementId::Name(format!("{}-starts-nothing", list.scope).into()),
                strings.project_add.processes_none_label,
                list.processes.is_empty(),
            )
            .detail(strings.project_add.processes_none_detail)
            .on_change(move |nothing, _, cx| {
                turn.update(cx, |form, cx| form.edit(Edit::StartsNothing(nothing), cx));
            }),
        )
    });

    let count = list.processes.len();
    let cards: Vec<AnyElement> = list
        .processes
        .iter()
        .enumerate()
        .map(|(index, draft)| {
            let folded = list.folded && known.contains(&draft.key);

            card(form, &list, index, draft, folded, window, cx)
        })
        .collect();

    let mut section = Section::new(strings.project_add.processes_title).action(add);

    if count > 1 {
        section = section.aside(
            div()
                .font_data()
                .text_small()
                .text_color(colors.ink_3)
                .child(count.to_string()),
        );
    }

    section
        .child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .children(nothing)
                .children(cards),
        )
        .into_any_element()
}

fn ports_summary(draft: &ProcessDraft, names: &WebNames) -> String {
    draft
        .rows
        .iter()
        .map(|row| {
            if row.publish && !row.web.is_empty() {
                let shown = address(names, row).unwrap_or_else(|| row.web.clone());

                format!("{} → {shown}", row.port)
            } else {
                row.port.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn process_words(problem: ProcessProblem, cx: &App) -> (&'static str, &'static str) {
    let strings = &t(cx).project_add;

    match problem {
        ProcessProblem::Id => ("id", strings.processes_id),
        ProcessProblem::IdTaken => ("id", strings.processes_id_taken),
        ProcessProblem::Dir => ("dir", strings.processes_dir),
        ProcessProblem::Cmd => ("cmd", strings.processes_cmd),
    }
}

fn grid(columns: usize) -> gpui::Div {
    div().grid().grid_cols(columns as u16).gap_5()
}

#[allow(clippy::too_many_arguments)]
fn card<S: ProcessForm>(
    form: &Entity<S>,
    list: &ProcessList,
    index: usize,
    draft: &ProcessDraft,
    folded: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let scope = list.scope;
    let key = draft.key;
    let problem = list.problems.get(index).copied().flatten();
    let rows = list.row_problems.get(index).cloned().unwrap_or_default();
    let span_problem = list
        .span_problems
        .as_ref()
        .and_then(|problems| problems.get(index).copied().flatten());
    let refused = problem.is_some() || span_problem.is_some() || rows.iter().any(Option::is_some);
    let opened = window.use_keyed_state(named(scope, key, "open"), cx, |_, _| !folded);
    // A fold hiding a refusal would leave the reader with a button that does nothing.
    let open = *opened.read(cx) || refused;
    let (field, words) = problem.map_or((None, None), |problem| {
        let (field, words) = process_words(problem, cx);

        (Some(field), Some(words))
    });
    let summary = [draft.dir.as_str(), draft.cmd.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");

    let toggle = opened.clone();
    let header = div()
        .id(named(scope, key, "fold"))
        .flex()
        .items_start()
        .gap_3()
        .rounded_sm()
        .p_2()
        .m(u(-8.))
        .cursor_pointer()
        .hover(|style| style.bg(colors.raised))
        .on_click(move |_, _, cx| {
            toggle.update(cx, |open, cx| {
                *open = !*open;
                cx.notify();
            })
        })
        .child(
            svg()
                .path(
                    if open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    }
                    .path(),
                )
                .size(u(14.))
                .mt(u(2.))
                .flex_none()
                .text_color(colors.ink_3),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .flex_none()
                                .font_data()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_control()
                                .text_color(colors.ink)
                                .child(if draft.id.is_empty() {
                                    strings.project_add.processes_unnamed.to_owned()
                                } else {
                                    draft.id.clone()
                                }),
                        )
                        .when(index == 0, |line| {
                            line.child(Label::new(strings.project_add.processes_main))
                        })
                        .child(
                            div()
                                .ml_auto()
                                .min_w_0()
                                .truncate()
                                .font_data()
                                .text_small()
                                .text_color(colors.ink_3)
                                .child(ports_summary(draft, list.names)),
                        ),
                )
                .when(!summary.is_empty(), |column| {
                    column.child(
                        div()
                            .truncate()
                            .font_data()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(summary),
                    )
                }),
        );

    let body = open.then(|| {
        fields(
            form,
            list,
            draft,
            field,
            words,
            span_problem,
            &rows,
            window,
            cx,
        )
    });

    let remove = (list.bare || list.processes.len() > 1).then(|| {
        let remove = edit(form, Edit::RemoveProcess(key));

        IconButton::new(
            named(scope, key, "remove"),
            IconName::X,
            fill(strings.project_add.processes_remove, &[("id", &draft.id)]),
        )
        .variant(ButtonVariant::Discreet)
        .on_click(move |_, _, cx| remove(cx))
    });

    Panel::new()
        .inset(ui::Inset::Lg)
        .child(
            div()
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(header)
                        .children(body),
                )
                .children(remove),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn fields<S: ProcessForm>(
    form: &Entity<S>,
    list: &ProcessList,
    draft: &ProcessDraft,
    field: Option<&'static str>,
    words: Option<&'static str>,
    span_problem: Option<SpanProblem>,
    rows: &[Option<RowProblem>],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let strings = t(cx);
    let scope = list.scope;
    let key = draft.key;
    let problem_of = |name: &str| (field == Some(name)).then_some(words).flatten();
    let help_unless = |name: &str, help: &'static str| {
        if field == Some(name) {
            None
        } else {
            Some(help)
        }
    };
    let text = |name: &'static str,
                value: &str,
                placeholder: &str,
                make: fn(u64, String) -> Edit,
                window: &mut Window,
                cx: &mut App| {
        let form = form.clone();

        bound(
            named(scope, key, name),
            value,
            placeholder.to_owned(),
            window,
            cx,
            move |value, cx| {
                form.update(cx, |form, cx| form.edit(make(key, value), cx));
            },
        )
    };

    let id = text(
        "id",
        &draft.id,
        strings.project_add.processes_id_placeholder,
        Edit::Id,
        window,
        cx,
    );
    let dir = text(
        "dir",
        &draft.dir,
        strings.project_add.processes_dir_placeholder,
        Edit::Dir,
        window,
        cx,
    );
    let cmd = text(
        "cmd",
        &draft.cmd,
        strings.project_add.form_cmd_placeholder,
        Edit::Cmd,
        window,
        cx,
    );
    let install_placeholder = fill(
        strings.project.overview_derived_from,
        &[("pkgmgr", draft.pkgmgr.as_str())],
    );
    let install = text(
        "install",
        &draft.install,
        &install_placeholder,
        Edit::Install,
        window,
        cx,
    );

    let with_help = |field: Field, help: Option<&'static str>| match help {
        Some(help) => field.help(help),
        None => field,
    };

    let mut pkgmgr = Select::new(
        named(scope, key, "pkgmgr"),
        strings.project_add.form_pkgmgr_label,
        draft.pkgmgr.as_str(),
    )
    .text(FieldText::Data);

    for manager in PACKAGE_MANAGERS {
        pkgmgr = pkgmgr.option(manager.as_str(), manager.as_str());
    }

    let picked = form.clone();
    let pkgmgr = pkgmgr.on_change(move |value, _, cx| {
        let Some(manager) = PACKAGE_MANAGERS
            .into_iter()
            .find(|manager| manager.as_str() == value.as_ref())
        else {
            return;
        };

        picked.update(cx, |form, cx| form.edit(Edit::Pkgmgr(key, manager), cx));
    });

    let first = grid(3)
        .child(with_help(
            Field::new(
                strings.project_add.processes_id_label,
                TextField::line(&id).wrong(problem_of("id").is_some()),
            )
            .required(true)
            .problem(problem_of("id")),
            help_unless("id", strings.project_add.processes_id_help),
        ))
        .child(with_help(
            Field::new(
                strings.project_add.processes_dir_label,
                TextField::line(&dir).wrong(problem_of("dir").is_some()),
            )
            .problem(problem_of("dir")),
            help_unless("dir", strings.project_add.processes_dir_help),
        ))
        .child(Field::new(strings.project_add.form_pkgmgr_label, pkgmgr));

    let second = grid(2)
        .child(with_help(
            Field::new(
                strings.project_add.form_cmd_label,
                TextField::line(&cmd).wrong(problem_of("cmd").is_some()),
            )
            .required(true)
            .problem(problem_of("cmd")),
            help_unless("cmd", strings.project_add.form_cmd_help),
        ))
        .child(
            Field::new(
                strings.project.overview_install_cmd,
                TextField::line(&install),
            )
            .help(fill(
                strings.project_config.install_help,
                &[("pkgmgr", draft.pkgmgr.as_str())],
            )),
        );

    let span = list.span_problems.is_some().then(|| {
        let spanned = form.clone();
        let state = bound_number(
            named(scope, key, "span"),
            draft.span,
            window,
            cx,
            move |value, cx| {
                spanned.update(cx, |form, cx| form.edit(Edit::Span(key, value), cx));
            },
        );
        let label = strings.project_add.processes_span_label;
        let refused = span_problem.map(|problem| match problem {
            SpanProblem::Span => fill(
                strings.project_add.processes_span,
                &[("max", &PORT_SPAN_MAX.to_string())],
            ),
            SpanProblem::SpanTaken => strings.project_add.processes_span_taken.to_owned(),
        });
        let field = Field::new(
            label,
            div().w(u(160.)).child(
                NumberField::new(
                    &state,
                    fill(strings.common.decrease, &[("label", label)]),
                    fill(strings.common.increase, &[("label", label)]),
                )
                .wrong(refused.is_some()),
            ),
        );
        let field = if refused.is_some() {
            field.problem(refused)
        } else {
            field.help(fill(
                strings.project_add.processes_span_help,
                &[("range", &span_range(draft))],
            ))
        };

        grid(2).child(field)
    });

    div()
        .mt_6()
        .flex()
        .flex_col()
        .gap_6()
        .child(first)
        .child(second)
        .children(span)
        .child(ports(form, list, draft, rows, window, cx))
        .into_any_element()
}

fn row_words(problem: RowProblem, cx: &App) -> (&'static str, &'static str) {
    let strings = &t(cx).project_add;

    match problem {
        RowProblem::Label => ("label", strings.ports_label),
        RowProblem::LabelTaken => ("label", strings.ports_label_taken),
        RowProblem::Port => ("port", strings.ports_port),
        RowProblem::PortTaken => ("port", strings.ports_port_taken),
        RowProblem::Web => ("web", strings.form_subdomain_invalid),
        RowProblem::WebLong => ("web", strings.form_subdomain_long),
        RowProblem::WebTaken => ("web", strings.form_subdomain_taken),
    }
}

/// The label and port columns; a label with no width fills what is left.
fn columns(exposed: bool) -> (Option<gpui::Rems>, Option<gpui::Rems>) {
    (exposed.then(|| u(132.)), Some(u(88.)))
}

fn ports<S: ProcessForm>(
    form: &Entity<S>,
    list: &ProcessList,
    draft: &ProcessDraft,
    problems: &[Option<RowProblem>],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let exposed = list.exposure.is_some();
    let published = exposed && draft.rows.iter().any(|row| row.publish);
    let (label_width, port_width) = columns(exposed);
    let cell = |width: Option<gpui::Rems>, content: AnyElement| match width {
        Some(width) => div().w(width).flex_none().child(content),
        None => div().flex_1().min_w_0().child(content),
    };

    let head = div()
        .flex()
        .items_center()
        .gap_3()
        .border_b_1()
        .border_color(colors.line)
        .bg(colors.sunken)
        .px_3()
        .py_2()
        .child(cell(
            label_width,
            Label::new(strings.project_add.ports_label_label).into_any_element(),
        ))
        .child(cell(
            port_width,
            Label::new(strings.project_add.form_port_label).into_any_element(),
        ))
        .when(exposed, |head| {
            head.child(
                div()
                    .flex_1()
                    .child(Label::new(strings.project_add.ports_web_column)),
            )
        })
        .child(div().w(u(28.)).flex_none());

    let rows: Vec<AnyElement> = draft
        .rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            port_row(
                form,
                list,
                draft.key,
                index,
                row,
                problems.get(index).copied().flatten(),
                window,
                cx,
            )
        })
        .collect();

    let add = {
        let add = edit(form, Edit::AddRow(draft.key));

        Button::new(
            named(list.scope, draft.key, "add-port"),
            strings.project_add.ports_add,
        )
        .icon(IconName::Plus)
        .size(ButtonSize::Sm)
        .on_click(move |_, _, cx| add(cx))
    };

    let caddy = list
        .exposure
        .filter(|exposure| exposure.provider == Provider::Caddy && published)
        .map(|exposure| {
            div().text_small().text_color(colors.ink_3).child(fill(
                strings.project_add.ports_caddy_dns,
                &[("host", &exposure.host)],
            ))
        });

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(Label::new(strings.project_add.ports_title))
                .child(
                    div()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(if exposed {
                            strings.project_add.ports_help_published
                        } else {
                            strings.project_add.ports_help_local
                        }),
                ),
        )
        .child(
            div()
                .rounded_md()
                .border_1()
                .border_color(colors.line)
                .bg(colors.surface)
                .overflow_hidden()
                .child(head)
                .children(rows),
        )
        .children(caddy)
        .child(div().child(add))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn port_row<S: ProcessForm>(
    form: &Entity<S>,
    list: &ProcessList,
    process: u64,
    index: usize,
    row: &PortRow,
    problem: Option<RowProblem>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let scope = list.scope;
    let exposed = list.exposure.is_some();
    let (label_width, port_width) = columns(exposed);
    let key = row.key;
    let (field, words) = problem.map_or((None, None), |problem| {
        let (field, words) = row_words(problem, cx);

        (Some(field), Some(words))
    });
    let at = |name: &str| ElementId::Name(format!("{scope}-{process}-{key}-{name}").into());
    let warned =
        exposed && row.publish && problem.is_none() && !row.whole && spans_several_levels(&row.web);

    // A stored name already reads whole in its field, until new affixes rename it.
    let named = (exposed && row.publish && problem.is_none() && !list.names.domain.is_empty())
        .then(|| address(list.names, row))
        .flatten()
        .filter(|named| *named != row.web.trim());

    let label = {
        let form = form.clone();

        bound(
            at("label"),
            &row.label,
            strings.project_add.ports_label_placeholder,
            window,
            cx,
            move |value, cx| {
                form.update(cx, |form, cx| {
                    form.edit(Edit::RowLabel(process, key, value), cx)
                });
            },
        )
    };
    let port = {
        let form = form.clone();

        bound_number(at("port"), row.port, window, cx, move |value, cx| {
            form.update(cx, |form, cx| {
                form.edit(Edit::RowPort(process, key, value), cx)
            });
        })
    };

    let sized = |width: Option<gpui::Rems>, content: AnyElement| match width {
        Some(width) => div().w(width).flex_none().child(content),
        None => div().flex_1().min_w_0().child(content),
    };

    let web = exposed.then(|| {
        let publish = {
            let form = form.clone();

            CheckLine::new(
                at("publish"),
                strings.project_add.ports_publish,
                row.publish,
            )
            .on_change(move |value, _, cx| {
                form.update(cx, |form, cx| {
                    form.edit(Edit::RowPublish(process, key, value), cx)
                });
            })
        };

        let rest = if row.publish {
            let typed = form.clone();
            let state = bound(
                at("web"),
                &row.web,
                list.placeholder.to_owned(),
                window,
                cx,
                move |value, cx| {
                    typed.update(cx, |form, cx| {
                        form.edit(Edit::RowWeb(process, key, value), cx)
                    });
                },
            );
            let generate = edit(form, Edit::GenerateRowWeb(process, key));

            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(TextField::line(&state).wrong(field == Some("web"))),
                )
                .child(
                    IconButton::new(
                        at("generate"),
                        IconName::Wand2,
                        strings.project_add.form_subdomain_generate,
                    )
                    .variant(ButtonVariant::Discreet)
                    .on_click(move |_, _, cx| generate(cx)),
                )
                .into_any_element()
        } else {
            div()
                .text_small()
                .text_color(colors.ink_3)
                .child(strings.project_add.ports_local)
                .into_any_element()
        };

        div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(publish)
            .child(rest)
    });

    let remove = if index > 0 {
        let remove = edit(form, Edit::RemoveRow(process, key));

        IconButton::new(
            at("remove"),
            IconName::X,
            fill(strings.project_add.ports_remove, &[("label", &row.label)]),
        )
        .variant(ButtonVariant::Discreet)
        .on_click(move |_, _, cx| remove(cx))
        .into_any_element()
    } else {
        div().w(u(28.)).flex_none().into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .gap(u(6.))
        .when(index > 0, |line| {
            line.border_t_1().border_color(colors.line)
        })
        .px_3()
        .py(u(10.))
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(sized(
                    label_width,
                    TextField::line(&label)
                        .wrong(field == Some("label"))
                        .into_any_element(),
                ))
                .child(sized(
                    port_width,
                    TextField::line(&port)
                        .wrong(field == Some("port"))
                        .into_any_element(),
                ))
                .children(web)
                .child(remove),
        )
        .children(named.map(|named| {
            div()
                .pl(u(244.))
                .truncate()
                .font_data()
                .text_small()
                .text_color(colors.ink_3)
                .child(named)
        }))
        .children(words.map(|words| div().text_small().text_color(colors.danger).child(words)))
        .children(warned.then(|| {
            div()
                .text_small()
                .text_color(colors.ink_3)
                .child(strings.project_add.form_subdomain_deep)
        }))
        .into_any_element()
}
