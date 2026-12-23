use std::sync::LazyLock;

use contract::Project;
use contract::schema::{PROJECT_DIR_MAX, PROJECT_DIR_PATTERN};
use gpui::{App, ElementId, ParentElement, Styled, Window, div, prelude::FluentBuilder};
use regex::Regex;
use ui::scale::u;
use ui::{Button, ButtonSize, Field, IconName, TextField};

use crate::i18n::{fill, t};
use crate::views::project::arrangement::folders_in_order;
use crate::views::project::fields::bound;

static DIR: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(PROJECT_DIR_PATTERN).ok());

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderProblem {
    Unfit,
    /// The folder of this other project, or one inside it.
    InsideProject(String),
}

/// The folder grouping a project, empty when it sits directly in the projects folder.
pub fn group_of(dir: &str) -> &str {
    dir.trim_end_matches('/')
        .rsplit_once('/')
        .map_or("", |(group, _)| group)
}

pub fn leaf_of(dir: &str) -> &str {
    let dir = dir.trim_end_matches('/');

    dir.rsplit_once('/').map_or(dir, |(_, leaf)| leaf)
}

pub fn cleaned(folder: &str) -> &str {
    folder.trim().trim_matches('/')
}

pub fn under(folder: &str, name: &str) -> String {
    [folder, name]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

/// The projects directly in the projects folder first, then each folder in alphabetical order.
pub fn grouped(projects: &[Project]) -> Vec<(String, Vec<&Project>)> {
    let mut groups: Vec<(String, Vec<&Project>)> = Vec::new();

    for project in projects {
        let folder = group_of(&project.dir);

        match groups.iter_mut().find(|(held, _)| held == folder) {
            Some((_, held)) => held.push(project),
            None => groups.push((folder.to_owned(), vec![project])),
        }
    }

    groups.sort_by_key(|(folder, _)| folder.to_lowercase());
    groups
}

pub fn folders(projects: &[Project]) -> Vec<String> {
    grouped(projects)
        .into_iter()
        .map(|(folder, _)| folder)
        .filter(|folder| !folder.is_empty())
        .collect()
}

pub fn folder_problem(folder: &str, others: &[Project]) -> Option<FolderProblem> {
    let folder = cleaned(folder);

    if folder.is_empty() {
        return None;
    }

    let fits = DIR.as_ref().is_some_and(|dir| dir.is_match(folder))
        && u64::try_from(folder.len()).is_ok_and(|length| length < PROJECT_DIR_MAX);

    if !fits {
        return Some(FolderProblem::Unfit);
    }

    others
        .iter()
        .find(|other| folder == other.dir || folder.starts_with(&format!("{}/", other.dir)))
        .map(|other| FolderProblem::InsideProject(other.name.clone()))
}

pub struct FolderField<'a> {
    pub key: &'static str,
    pub value: &'a str,
    pub folders: &'a [String],
    pub problem: Option<FolderProblem>,
    /// False for an agent that cannot move a project: the field is read only and says so.
    pub open: bool,
}

/// The folders already in use are one click away, so two projects never land in two spellings of one name.
pub fn folder_field(
    field: FolderField<'_>,
    window: &mut Window,
    cx: &mut App,
    on_change: impl Fn(String, &mut App) + Clone + 'static,
) -> Field {
    let words = &t(cx).project_config;
    let state = bound(
        field.key,
        field.value,
        words.folder_placeholder,
        window,
        cx,
        on_change.clone(),
    );
    let current = cleaned(field.value).to_owned();

    let offered: Vec<Button> = folders_in_order(field.folders, cx)
        .iter()
        .filter(|folder| field.open && **folder != current)
        .map(|folder| {
            let (pick, picked) = (on_change.clone(), folder.clone());

            Button::new(
                ElementId::Name(format!("{}-{folder}", field.key).into()),
                folder.clone(),
            )
            .icon(IconName::Folder)
            .size(ButtonSize::Sm)
            .on_click(move |_, _, cx| pick(picked.clone(), cx))
        })
        .collect();

    let problem = field.problem.map(|problem| match problem {
        FolderProblem::Unfit => words.folder_unfit.to_owned(),
        FolderProblem::InsideProject(name) => fill(words.folder_inside_project, &[("name", &name)]),
    });

    Field::new(
        words.folder_label,
        div()
            .flex()
            .flex_col()
            .gap_2()
            .max_w(u(384.))
            .child(
                TextField::line(&state)
                    .wrong(problem.is_some())
                    .disabled(!field.open),
            )
            .when(!offered.is_empty(), |column| {
                column.child(div().flex().flex_wrap().gap_2().children(offered))
            }),
    )
    .help(if field.open {
        words.folder_help
    } else {
        words.folder_agent_too_old
    })
    .problem(problem)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str, dir: &str) -> Project {
        serde_json::from_value(serde_json::json!({
            "name": name, "dir": dir, "path": format!("/p/{dir}"), "state": "stopped", "processes": []
        }))
        .unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn a_folder_reads_apart_from_the_projects_own_name() {
        assert_eq!((group_of("shop"), leaf_of("shop")), ("", "shop"));
        assert_eq!(
            (group_of("acme/web/shop"), leaf_of("acme/web/shop")),
            ("acme/web", "shop")
        );
        assert_eq!(under("", "shop"), "shop");
        assert_eq!(under("acme", "shop"), "acme/shop");
        assert_eq!(cleaned(" /acme/ "), "acme");
    }

    #[test]
    fn projects_are_grouped_by_folder_the_loose_ones_first() {
        let projects = [
            project("b", "Zeta/b"),
            project("a", "acme/a"),
            project("loose", "loose"),
            project("c", "acme/c"),
        ];
        let names: Vec<(String, Vec<String>)> = grouped(&projects)
            .into_iter()
            .map(|(folder, held)| (folder, held.iter().map(|one| one.name.clone()).collect()))
            .collect();

        assert_eq!(
            names,
            [
                (String::new(), vec!["loose".to_owned()]),
                ("acme".to_owned(), vec!["a".to_owned(), "c".to_owned()]),
                ("Zeta".to_owned(), vec!["b".to_owned()]),
            ]
        );
        assert_eq!(folders(&projects), ["acme", "Zeta"]);
    }

    #[test]
    fn a_folder_no_shell_would_split_and_no_project_holds_is_taken() {
        let others = [project("api", "acme/api")];

        for fit in ["", "acme", "acme/", "Acme-2.0/web", "acme/apis"] {
            assert_eq!(folder_problem(fit, &others), None, "{fit:?}");
        }

        for unfit in ["two words", "../up", ".hidden", "-dash", "a//b"] {
            assert_eq!(
                folder_problem(unfit, &others),
                Some(FolderProblem::Unfit),
                "{unfit:?}"
            );
        }

        for inside in ["acme/api", "acme/api/docs"] {
            assert_eq!(
                folder_problem(inside, &others),
                Some(FolderProblem::InsideProject("api".to_owned())),
                "{inside:?}"
            );
        }
    }
}
