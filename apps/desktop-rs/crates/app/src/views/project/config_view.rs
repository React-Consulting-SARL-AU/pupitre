use gpui::{
    AnyElement, App, Context, ElementId, Entity, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use ui::scale::u;
use ui::{
    ActionBar, ActiveTheme, Button, ButtonVariant, Callout, CalloutTone, CheckLine, Field,
    FieldText, IconName, Inset, Panel, ScrollArea, Section, Select, SwitchLine, Tab, TextField,
    TypeExt,
};

use crate::i18n::{fill, locale, t};
use crate::looks::state_word;
use crate::stores::snapshot::Snapshot;
use crate::views::access::keys::keys;
use crate::views::project::config::{Part, ProjectConfig, Run};
use crate::views::project::fields::bound;
use crate::views::project::folder::{FolderField, folder_field};
use crate::views::project::naming_fields::{NamingFields, naming_section};
use crate::views::project::process_card::{ProcessForm, ProcessList, process_list};
use crate::views::project::processes::{Access, Edit};
use crate::views::project::store::ProjectPage;
use crate::views::scaffold::said;

const RUNTIME_TOOLS: [&str; 7] = ["node", "java", "python", "go", "php", "ruby", "rust"];

impl ProcessForm for ProjectConfig {
    fn edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        ProjectConfig::edit(self, edit, cx);
    }
}

/// The tools the machine carries in more than one version: only those can be pinned.
fn pinnable(services: &[contract::Service]) -> Vec<(&'static str, contract::Service)> {
    RUNTIME_TOOLS
        .into_iter()
        .filter_map(|tool| {
            services
                .iter()
                .find(|service| service.id == format!("runtime.{tool}"))
                .filter(|service| {
                    service
                        .versions
                        .as_ref()
                        .is_some_and(|versions| !versions.is_empty())
                })
                .map(|service| (tool, service.clone()))
        })
        .collect()
}

// Source and name are absent on purpose: they only change by removing the project.
pub fn config_body(
    page: &mut ProjectPage,
    window: &mut Window,
    cx: &mut Context<ProjectPage>,
) -> AnyElement {
    let Some(config) = page.config(cx) else {
        return div().into_any_element();
    };
    let services = Snapshot::get(cx)
        .read(cx)
        .of(Some(&page.server))
        .map(|snapshot| snapshot.services.clone())
        .unwrap_or_default();

    config_panel(&config, &services, window, cx)
}

fn part_label(part: Part, cx: &App) -> &'static str {
    let strings = &t(cx).project_config;

    match part {
        Part::General => strings.part_general,
        Part::Runtimes => strings.part_runtimes,
        Part::Processes => strings.part_processes,
        Part::Access => strings.part_access,
    }
}

pub fn config_panel(
    config: &Entity<ProjectConfig>,
    services: &[contract::Service],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let held = config.read(cx);
    let runtimes = pinnable(services);
    let parts: Vec<Part> = [Part::General, Part::Runtimes, Part::Processes, Part::Access]
        .into_iter()
        .filter(|part| match part {
            Part::Runtimes => !runtimes.is_empty(),
            Part::Access => !held.draft.processes.is_empty(),
            Part::General | Part::Processes => true,
        })
        .collect();
    let part = if parts.contains(&held.part) {
        held.part
    } else {
        Part::General
    };
    let refused = held.refused();
    let count = held.draft.processes.len();
    let saving = matches!(held.run, Run::Saving);
    let ready = held.ready();
    let changed = held.changed();
    let restarts = held.restarts();
    let dropped = held.dropped();
    let renames = held.renames().len();
    let destination = held
        .destination()
        .filter(|_| held.folder_problem().is_none());
    let standing = held.project.dir.clone();

    let tabs: Vec<AnyElement> = parts
        .iter()
        .map(|shown| {
            let shown = *shown;
            let entity = config.clone();
            let label = part_label(shown, cx);
            let mut tab = Tab::new(
                ElementId::Name(format!("config-part-{label}").into()),
                label,
            )
            .vertical()
            .selected(shown == part)
            .on_click(move |_, _, cx| entity.update(cx, |config, cx| config.set_part(shown, cx)));

            if shown == Part::Processes && count > 1 {
                tab = tab.count(count);
            }

            div()
                .flex()
                .items_center()
                .gap_2()
                .child(tab)
                .when(shown == Part::Processes && refused, |line| {
                    line.child(div().size(u(6.)).rounded_full().bg(colors.danger))
                })
                .into_any_element()
        })
        .collect();

    let content = match part {
        Part::General => general(config, window, cx),
        Part::Runtimes => runtimes_part(config, &runtimes, cx),
        Part::Processes => processes_part(config, window, cx),
        Part::Access => access(config, window, cx),
    };

    let outcome = outcome(config, cx);

    let consequences: Vec<String> = [
        destination.map(|to| {
            fill(
                strings.project_config.folder_moves,
                &[("from", &standing), ("to", &to)],
            )
        }),
        (!restarts.is_empty()).then(|| {
            fill(
                strings.project_config.restarts,
                &[("processes", &restarts.join(", "))],
            )
        }),
        (renames > 0).then(|| locale(cx).plural(strings.project_config.renamed, renames)),
        (!dropped.is_empty()).then(|| {
            fill(
                strings.project_config.dropped,
                &[("hostnames", &dropped.join(", "))],
            )
        }),
    ]
    .into_iter()
    .flatten()
    .collect();

    let discard = (changed && !saving).then(|| {
        let entity = config.clone();

        Button::new("config-discard", strings.project_config.discard)
            .icon(IconName::RotateCcw)
            .variant(ButtonVariant::Discreet)
            .on_click(move |_, _, cx| entity.update(cx, |config, cx| config.discard(cx)))
    });

    let save = {
        let entity = config.clone();

        Button::new("config-save", strings.project_config.save)
            .icon(IconName::Save)
            .variant(ButtonVariant::Inverse)
            .disabled(!ready || saving)
            .loading(saving)
            .on_click(move |_, _, cx| entity.update(cx, |config, cx| config.save(cx)))
    };

    div()
        .flex()
        .flex_col()
        .size_full()
        .child(
            div().flex_1().min_h_0().child(
                ScrollArea::new("config-scroll").child(
                    div()
                        .flex()
                        .items_start()
                        .gap(u(48.))
                        .px_8()
                        .py_8()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .w(u(180.))
                                .flex_none()
                                .children(tabs),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(u(32.))
                                .flex_1()
                                .min_w_0()
                                .max_w(u(768.))
                                .child(content)
                                .children(outcome),
                        ),
                ),
            ),
        )
        .child(
            div().flex_none().child(
                ActionBar::new()
                    .column(false)
                    .note(div().flex().flex_col().gap_1().children(consequences))
                    .children(discard)
                    .child(save),
            ),
        )
        .into_any_element()
}

fn general(config: &Entity<ProjectConfig>, window: &mut Window, cx: &mut App) -> AnyElement {
    let strings = t(cx);
    let held = config.read(cx);
    let (boot, branch, repo, address, repos, repo_refused) = (
        held.draft.boot,
        held.draft.branch.clone(),
        held.project.repo.is_some(),
        held.draft.repo.clone(),
        held.repos,
        held.repo_refused(),
    );

    let starts = !held.draft.processes.is_empty();
    let boot = {
        let entity = config.clone();

        CheckLine::new("config-boot", strings.project_add.form_boot_label, boot)
            .detail(strings.project_add.form_boot_detail)
            .on_change(move |value, _, cx| {
                entity.update(cx, |config, cx| config.set_boot(value, cx))
            })
    };

    let (folder, folders, moves, problem, sortable) = {
        let held = config.read(cx);

        (
            held.draft.folder.clone(),
            held.folders(),
            held.moves,
            held.folder_problem(),
            held.sortable(),
        )
    };

    let folder = sortable.then(|| {
        let typed = config.clone();

        folder_field(
            FolderField {
                key: "config-folder",
                value: &folder,
                folders: &folders,
                problem,
                open: moves,
            },
            window,
            cx,
            move |value, cx| typed.update(cx, |config, cx| config.set_folder(value, cx)),
        )
    });

    let source = repo.then(|| {
        let typed = config.clone();
        let state = bound(
            "config-repo",
            &address,
            strings.project_add.form_source_placeholder,
            window,
            cx,
            move |value, cx| typed.update(cx, |config, cx| config.set_repo(value, cx)),
        );
        let help = if repos {
            strings.project_config.repo_help
        } else {
            strings.project_config.repo_agent_too_old
        };

        Field::new(
            strings.project_config.repo_label,
            div().child(TextField::line(&state).disabled(!repos)),
        )
        .help(help)
        .problem(repo_refused.then_some(strings.project_config.repo_refused))
    });

    let typed = config.clone();
    let state = bound(
        "config-branch",
        &branch,
        strings.project_add.form_branch_placeholder,
        window,
        cx,
        move |value, cx| typed.update(cx, |config, cx| config.set_branch(value, cx)),
    );

    Section::new(strings.project_config.start_title)
        .child(
            Panel::new().inset(Inset::Lg).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .children(starts.then_some(boot))
                    .children(folder)
                    .children(source)
                    .child(
                        Field::new(
                            strings.project_add.form_branch_label,
                            div()
                                .max_w(u(384.))
                                .child(TextField::line(&state).disabled(!repo)),
                        )
                        .help(strings.project_config.branch_help),
                    ),
            ),
        )
        .into_any_element()
}

fn runtimes_part(
    config: &Entity<ProjectConfig>,
    held: &[(&'static str, contract::Service)],
    cx: &mut App,
) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let pinned = config.read(cx).draft.runtimes.clone();

    let fields = held.iter().map(|(tool, service)| {
        let versions = service.versions.clone().unwrap_or_default();
        let entity = config.clone();
        let tool = *tool;
        let mut select = Select::new(
            ElementId::Name(format!("config-runtime-{tool}").into()),
            service.name.clone(),
            pinned.get(tool).cloned().unwrap_or_default(),
        )
        .text(FieldText::Data)
        .option(
            "",
            fill(
                strings.project_config.runtimes_default,
                &[("version", versions.first().map_or("", String::as_str))],
            ),
        );

        for version in &versions {
            select = select.option(version.clone(), version.clone());
        }

        Field::new(
            service.name.clone(),
            select.on_change(move |version, _, cx| {
                let version = version.to_string();

                entity.update(cx, |config, cx| config.set_runtime(tool, &version, cx));
            }),
        )
    });

    Section::new(strings.project_config.runtimes_title)
        .child(
            Panel::new().inset(Inset::Lg).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        div()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(strings.project_config.runtimes_help),
                    )
                    .child(div().grid().grid_cols(2).gap_6().children(fields)),
            ),
        )
        .into_any_element()
}

fn processes_part(config: &Entity<ProjectConfig>, window: &mut Window, cx: &mut App) -> AnyElement {
    let held = config.read(cx);
    let count = held.draft.processes.len();
    let processes = held.draft.processes.clone();
    let exposure = held.exposure.clone();
    let placeholder = held.project.name.clone();
    let bare = held.bare;
    let problems = (0..count)
        .map(|index| held.process_problem(index))
        .collect();
    let row_problems = (0..count).map(|index| held.row_problems(index)).collect();
    let span_problems = held
        .spans()
        .then(|| (0..count).map(|index| held.span_problem(index)).collect());

    let names = held.names();
    let naming = held.server_naming().cloned();
    let typed = held.draft.naming.clone();
    let renames = held.renames();

    let naming = naming.map(|server| {
        let entity = config.clone();

        naming_section(
            NamingFields {
                scope: "config-naming",
                value: &typed,
                server: &server,
                renames: &renames,
            },
            window,
            cx,
            move |affix, value, cx| {
                entity.update(cx, |config, cx| config.set_affix(affix, value, cx))
            },
        )
    });

    let list = process_list(
        config,
        ProcessList {
            scope: "config",
            processes: &processes,
            problems,
            row_problems,
            span_problems,
            exposure: exposure.as_ref(),
            names: &names,
            placeholder: &placeholder,
            folded: true,
            bare,
        },
        window,
        cx,
    );

    div()
        .flex()
        .flex_col()
        .gap(u(32.))
        .children(naming)
        .child(list)
        .into_any_element()
}

fn access(config: &Entity<ProjectConfig>, window: &mut Window, cx: &mut App) -> AnyElement {
    let strings = &t(cx).project_config;
    let colors = cx.theme().colors;
    let held = config.read(cx);
    let gated = held.gated();
    let guarded = held.draft.protected;
    let exposed = held.exposure.is_some();
    let processes = held.draft.processes.clone();
    let declared = held.project.processes.clone();
    let name = held.project.name.clone();
    let keys_part = held.access.clone().filter(|_| gated).map(|store| {
        let title = fill(t(cx).access.keys_project_title, &[("name", &name)]);

        keys(&store, Some(&name), title, window, cx).into_any_element()
    });
    let opened = processes.iter().any(|process| {
        process.access == Access::Public || (process.access == Access::Project && !guarded)
    });
    let label = |access: Access| match access {
        Access::Project if guarded => strings.access_processes_project_protected,
        Access::Project => strings.access_processes_project_public,
        Access::Protected => strings.access_processes_protected,
        Access::Public => strings.access_processes_public,
    };

    let protection = {
        let entity = config.clone();

        SwitchLine::new(
            "config-protected",
            strings.access_protection_switch,
            guarded,
        )
        .disabled(!gated)
        .on_change(move |value, _, cx| {
            entity.update(cx, |config, cx| config.set_protected(value, cx))
        })
    };

    let rows = processes.iter().map(|process| {
        let hostnames: Vec<String> = declared
            .iter()
            .find(|held| held.id == process.id)
            .map(|held| {
                held.routes
                    .iter()
                    .filter_map(|route| route.hostname.clone())
                    .collect()
            })
            .unwrap_or_default();
        let entity = config.clone();
        let key = process.key;
        let mut select = Select::new(
            ElementId::Name(format!("config-access-{key}").into()),
            fill(strings.access_processes_label, &[("id", &process.id)]),
            process.access.as_str(),
        )
        .disabled(!gated);

        for access in Access::ALL {
            select = select.option(access.as_str(), label(access));
        }

        div()
            .flex()
            .items_center()
            .gap_4()
            .px_5()
            .py(u(14.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_data()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_control()
                            .text_color(colors.ink)
                            .child(process.id.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_data()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(if hostnames.is_empty() {
                                strings.access_processes_no_address.to_owned()
                            } else {
                                hostnames.join(" · ")
                            }),
                    ),
            )
            .child(
                div()
                    .w(u(240.))
                    .flex_none()
                    .child(select.on_change(move |value, _, cx| {
                        if let Some(access) = Access::parse(value) {
                            entity.update(cx, |config, cx| {
                                config.edit(Edit::Access(key, access), cx)
                            });
                        }
                    })),
            )
    });

    div()
        .flex()
        .flex_col()
        .gap(u(32.))
        .when(!gated, |part| {
            part.child(Callout::new(
                CalloutTone::Warn,
                strings.access_agent_too_old,
            ))
        })
        .when(gated && !exposed, |part| {
            part.child(Callout::new(CalloutTone::Info, strings.access_unexposed))
        })
        .child(
            Section::new(strings.access_protection_title).child(
                Panel::new().inset(Inset::Lg).child(
                    div().flex().flex_col().gap_1().child(protection).child(
                        div()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(if guarded {
                                strings.access_protection_on
                            } else {
                                strings.access_protection_off
                            }),
                    ),
                ),
            ),
        )
        .child(
            Section::new(strings.access_processes_title)
                .child(Panel::new().list().children(rows))
                .when(opened, |section| {
                    section.child(
                        div()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(strings.access_processes_public_help),
                    )
                }),
        )
        .children(keys_part)
        .into_any_element()
}

fn outcome(config: &Entity<ProjectConfig>, cx: &App) -> Vec<AnyElement> {
    let strings = t(cx);

    match &config.read(cx).run {
        Run::Idle | Run::Saving => Vec::new(),
        Run::Saved {
            project,
            warnings,
            sync,
        } => {
            let mut outcome = vec![
                Callout::new(
                    CalloutTone::Ok,
                    fill(
                        if project.is_bare() {
                            strings.project_config.saved_bare
                        } else {
                            strings.project_config.saved
                        },
                        &[
                            ("name", &project.name),
                            ("state", state_word(strings, project.state)),
                        ],
                    ),
                )
                .into_any_element(),
            ];

            outcome.extend(warnings.iter().map(|warning| {
                Callout::new(
                    CalloutTone::Warn,
                    fill(strings.project_config.warning, &[("warning", warning)]),
                )
                .into_any_element()
            }));

            if let Some(refused) = sync {
                let (message, fix) = said(strings, refused);

                outcome.push(
                    Callout::new(
                        CalloutTone::Warn,
                        fill(
                            strings.project_config.sync_refused,
                            &[("message", &message)],
                        ),
                    )
                    .fix(fix)
                    .into_any_element(),
                );
            }

            outcome
        }
        Run::Failed(error) => {
            let (message, fix) = said(strings, error);

            vec![
                Callout::new(CalloutTone::Danger, message)
                    .fix(fix)
                    .into_any_element(),
            ]
        }
    }
}
