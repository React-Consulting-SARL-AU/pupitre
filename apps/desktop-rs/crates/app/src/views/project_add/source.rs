use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, Callout, CalloutTone, EmptyState, Field, Icon, IconButton, IconName,
    LiveDuration, RadioGroup, RadioOption, ScrollArea, TextField, TypeExt, WaitingLine,
    WaitingNotice,
};

use crate::i18n::{fill, t};
use crate::stores::load::Load;
use crate::stores::navigation::{Navigation, View};
use crate::stores::snapshot::Snapshot;
use crate::views::install::duration::spoken;
use crate::views::project::fields::bound;
use crate::views::project::processes::nothing_detected;
use crate::views::project_add::folder_create::{folder_dialog, new_folder_button};
use crate::views::project_add::repos::repos;
use crate::views::project_add::store::{Detection, GITHUB_TOOL, ProjectAdd, SourceKind};
use crate::views::scaffold::refused;

const GITHUB: &str = "github";
const GIT: &str = "git";
const DIR: &str = "dir";

pub fn source_fields(
    form: &ProjectAdd,
    window: &mut Window,
    cx: &mut Context<ProjectAdd>,
) -> AnyElement {
    let strings = &t(cx).project_add;
    let kinds = {
        let entity = cx.entity();

        RadioGroup::cards(
            "project-add-kind",
            strings.source_label,
            match form.draft.kind {
                SourceKind::Github => GITHUB,
                SourceKind::Git => GIT,
                SourceKind::Dir => DIR,
            },
        )
        .option(
            RadioOption::new(GITHUB, strings.source_github_title)
                .icon(IconName::FolderGit2)
                .detail(strings.source_github_detail),
        )
        .option(
            RadioOption::new(GIT, strings.source_git_title)
                .icon(IconName::Link2)
                .detail(strings.source_git_detail),
        )
        .option(
            RadioOption::new(DIR, strings.source_dir_title)
                .icon(IconName::HardDrive)
                .detail(strings.source_dir_detail),
        )
        .on_change(move |value, _, cx| {
            let kind = match value.as_ref() {
                GITHUB => SourceKind::Github,
                DIR => SourceKind::Dir,
                _ => SourceKind::Git,
            };

            entity.update(cx, |form, cx| form.set_kind(kind, cx));
        })
    };

    let place = match form.draft.kind {
        SourceKind::Github => repos(form, window, cx),
        SourceKind::Git => {
            let entity = cx.entity();
            let state = bound(
                "project-add-source",
                &form.draft.source,
                strings.form_source_placeholder,
                window,
                cx,
                move |value, cx| entity.update(cx, |form, cx| form.set_source(value, cx)),
            );

            Field::new(
                strings.form_source_label,
                TextField::line(&state).on_submit(entered(cx)),
            )
            .required(true)
            .help(strings.form_source_help)
            .into_any_element()
        }
        SourceKind::Dir => folders(form, window, cx),
    };

    let branch = (form.draft.kind != SourceKind::Dir).then(|| {
        let entity = cx.entity();
        let state = bound(
            "project-add-branch",
            &form.draft.branch,
            strings.form_branch_placeholder,
            window,
            cx,
            move |value, cx| entity.update(cx, |form, cx| form.set_branch(value, cx)),
        );

        Field::new(
            strings.form_branch_label,
            TextField::line(&state).on_submit(entered(cx)),
        )
        .help(strings.form_branch_help)
    });

    // A private clone needs the git identity the GitHub module installs: warned before it fails.
    let unreachable = (form.draft.private_repo && !github_module(form, cx)).then(|| {
        Callout::new(CalloutTone::Warn, strings.github_module)
            .fix(Some(strings.github_module_fix))
            .action(
                Button::new("github-install", strings.github_install)
                    .icon(IconName::Package)
                    .on_click(|_, _, cx| {
                        Navigation::get(cx)
                            .update(cx, |navigation, cx| navigation.go_to(View::Services, cx));
                    }),
            )
            .bare()
    });

    div()
        .flex()
        .flex_col()
        .gap_6()
        .child(kinds)
        .child(place)
        .children(branch)
        .children(unreachable)
        .into_any_element()
}

fn github_module(form: &ProjectAdd, cx: &App) -> bool {
    Snapshot::get(cx)
        .read(cx)
        .of(Some(&form.server))
        .is_some_and(|snapshot| {
            snapshot
                .services
                .iter()
                .any(|service| service.id == GITHUB_TOOL)
        })
}

/// What the agent is reading, or what it read.
pub fn source_status(form: &ProjectAdd, cx: &Context<ProjectAdd>) -> Option<AnyElement> {
    let strings = &t(cx).project_add;
    let colors = cx.theme().colors;

    match &form.detection {
        Detection::Reading { branch, .. } => {
            let words = match (form.draft.kind, branch) {
                (SourceKind::Dir, _) => strings.form_source_reading_dir.to_owned(),
                (SourceKind::Github | SourceKind::Git, Some(branch)) => {
                    fill(strings.form_source_reading_branch, &[("branch", branch)])
                }
                (SourceKind::Github | SourceKind::Git, None) => {
                    strings.form_source_reading.to_owned()
                }
            };

            Some(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(WaitingLine::new("source-reading", words))
                    .child(
                        div()
                            .font_data()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(LiveDuration::new("source-reading-time", spoken(cx))),
                    )
                    .into_any_element(),
            )
        }
        Detection::Read { result, .. } => {
            let words = match result.processes.as_slice() {
                _ if nothing_detected(result) => if form.takes_bare() {
                    strings.form_source_read_nothing
                } else {
                    strings.form_source_read_nothing_old
                }
                .to_owned(),
                [only] => match only.port_hint {
                    Some(port) => fill(
                        strings.form_source_read,
                        &[
                            ("pkgmgr", only.pkgmgr.as_str()),
                            ("port", &port.to_string()),
                        ],
                    ),
                    None => fill(
                        strings.form_source_read_no_port,
                        &[("pkgmgr", only.pkgmgr.as_str())],
                    ),
                },
                processes => fill(
                    strings.form_source_read_processes,
                    &[(
                        "processes",
                        &processes
                            .iter()
                            .map(|process| process.id.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                    )],
                ),
            };

            Some(
                div()
                    .text_small()
                    .text_color(colors.ink_3)
                    .child(words)
                    .into_any_element(),
            )
        }
        Detection::Idle | Detection::Failed { .. } => None,
    }
}

/// What Enter does in a field of the form: send the step it stands on.
pub fn entered(cx: &Context<ProjectAdd>) -> impl Fn(&mut Window, &mut App) + 'static {
    let entity = cx.entity();

    move |_, cx| entity.update(cx, |form, cx| form.submit(cx))
}

fn crumbs(path: &str) -> Vec<(String, String)> {
    let mut at = String::new();

    path.split('/')
        .filter(|part| !part.is_empty())
        .map(|part| {
            at = if at.is_empty() {
                part.to_owned()
            } else {
                format!("{at}/{part}")
            };

            (part.to_owned(), at.clone())
        })
        .collect()
}

fn folders(form: &ProjectAdd, window: &mut Window, cx: &mut Context<ProjectAdd>) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let Some(folders) = &form.folders else {
        return WaitingNotice::new("folders-reading", strings.project_add.folders_loading)
            .into_any_element();
    };
    let path = folders.path.clone();

    let mut trail = vec![("".to_owned(), strings.project_add.folders_root.to_owned())];

    trail.extend(crumbs(&path).into_iter().map(|(name, at)| (at, name)));

    let last = trail.len() - 1;
    let trail = trail.into_iter().enumerate().map(|(index, (at, name))| {
        let entity = cx.entity();

        div()
            .flex()
            .items_center()
            .gap_1()
            .when(index > 0, |crumb| {
                crumb.child(Icon::new(IconName::ChevronRight, colors.ink_4).size(11.))
            })
            .child(
                div()
                    .id(ElementId::NamedInteger("crumb".into(), index as u64))
                    .font_data()
                    .text_small()
                    .text_color(if index == last {
                        colors.ink
                    } else {
                        colors.ink_3
                    })
                    .cursor_pointer()
                    .hover(|style| style.text_color(colors.ink))
                    .on_click(move |_, _, cx| {
                        let at = at.clone();

                        entity.update(cx, |form, cx| form.browse(at, cx));
                    })
                    .child(name),
            )
    });

    let list = match &folders.list {
        Load::Loading => WaitingNotice::new("folders-reading", strings.project_add.folders_loading)
            .into_any_element(),
        Load::Refused(error) => {
            let entity = cx.entity();
            let again = path.clone();

            refused("folders-refused", error, cx)
                .retry(strings.common.retry, move |_, cx| {
                    let again = again.clone();

                    entity.update(cx, |form, cx| form.browse(again, cx));
                })
                .bare()
                .into_any_element()
        }
        Load::Ready(names) if names.is_empty() => framed(
            EmptyState::new(strings.project_add.folders_empty).icon(IconName::Folder),
            cx,
        ),
        Load::Ready(names) => {
            let rows = names.iter().enumerate().map(|(index, name)| {
                let full = if path.is_empty() {
                    name.clone()
                } else {
                    format!("{path}/{name}")
                };
                let picked = form.draft.source == full;
                let (pick, enter) = (cx.entity(), cx.entity());
                let (chosen, opened) = (full.clone(), full);
                let id = ElementId::NamedInteger("folder".into(), index as u64);

                let row = div()
                    .id(id)
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py(u(10.))
                    .cursor_pointer()
                    .when(picked, |row| row.bg(colors.raised))
                    .hover(|style| style.bg(colors.raised))
                    .on_click(move |_, _, cx| {
                        let chosen = chosen.clone();

                        pick.update(cx, |form, cx| form.pick_folder(chosen, cx));
                    })
                    .child(
                        div()
                            .flex_none()
                            .child(Icon::new(IconName::Folder, colors.ink_3).size(12.)),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_data()
                            .text_small()
                            .text_color(colors.ink)
                            .child(name.clone()),
                    );

                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(index > 0, |line| {
                        line.border_t_1().border_color(colors.line)
                    })
                    .child(row)
                    .child(
                        div().mr_1().child(
                            IconButton::new(
                                ElementId::NamedInteger("folder-enter".into(), index as u64),
                                IconName::ChevronRight,
                                fill(strings.project_add.folders_enter, &[("folder", name)]),
                            )
                            .glyph(13.)
                            .on_click(move |_, _, cx| {
                                let opened = opened.clone();

                                enter.update(cx, |form, cx| form.browse(opened, cx));
                            }),
                        ),
                    )
            });

            framed(
                div().h(u(224.)).child(
                    ScrollArea::new("folders-list").child(div().flex().flex_col().children(rows)),
                ),
                cx,
            )
        }
    };

    let trail = div()
        .flex()
        .flex_wrap()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_1()
        .children(trail);
    let create = new_folder_button(form, cx);
    let dialog = folder_dialog(form, window, cx);

    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap_3()
                .child(trail)
                .child(create),
        )
        .child(list)
        .children(dialog)
        .into_any_element()
}

/// The sunken frame the folders sit in; the wait and a refusal stand outside it.
fn framed(list: impl IntoElement, cx: &Context<ProjectAdd>) -> AnyElement {
    let colors = cx.theme().colors;

    div()
        .rounded_md()
        .border_1()
        .border_color(colors.line)
        .bg(colors.sunken)
        .overflow_hidden()
        .child(list)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::crumbs;

    #[test]
    fn a_path_reads_as_crumbs_from_the_root() {
        assert_eq!(
            crumbs("flyleaf/api"),
            vec![
                ("flyleaf".to_owned(), "flyleaf".to_owned()),
                ("api".to_owned(), "flyleaf/api".to_owned())
            ]
        );
        assert!(crumbs("").is_empty());
    }
}
