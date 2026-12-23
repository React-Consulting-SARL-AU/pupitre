use std::collections::BTreeMap;

use contract::Project;
use gpui::App;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::memory::{recall, remember};
use crate::order::{arranged, moved, neighbour};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::project::folder::grouped;

const ORDER_KEY: &str = "sidebarProjectOrder";

/// Only the lists the reader reordered: the others keep the server's own order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Arrangement {
    folders: Vec<String>,
    projects: BTreeMap<String, Vec<String>>,
}

type Groups<'a> = Vec<(String, Vec<&'a Project>)>;

fn remembered(cx: &App) -> BTreeMap<String, Arrangement> {
    recall(cx, ORDER_KEY)
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

fn active(cx: &App) -> Option<String> {
    Servers::get(cx).read(cx).active().map(str::to_owned)
}

fn held(cx: &App) -> Arrangement {
    active(cx)
        .and_then(|server| remembered(cx).remove(&server))
        .unwrap_or_default()
}

fn names(projects: &[&Project]) -> Vec<String> {
    projects
        .iter()
        .map(|project| project.name.clone())
        .collect()
}

fn folder_names(groups: &Groups<'_>) -> Vec<String> {
    groups
        .iter()
        .map(|(folder, _)| folder.clone())
        .filter(|folder| !folder.is_empty())
        .collect()
}

impl Arrangement {
    /// The loose projects stay first, whatever the order of the folders.
    fn lay<'a>(&self, projects: &'a [Project]) -> Groups<'a> {
        let mut usual = grouped(projects);
        let folders = arranged(&folder_names(&usual), &self.folders);
        let rank = |folder: &String| folders.iter().position(|held| held == folder);

        usual.sort_by_key(|(folder, _)| rank(folder));

        for (folder, held) in &mut usual {
            if let Some(order) = self.projects.get(folder) {
                let order = arranged(&names(held), order);

                held.sort_by_key(|project| order.iter().position(|name| *name == project.name));
            }
        }

        usual
    }

    /// What no longer exists is forgotten.
    fn prune(&mut self, groups: &Groups<'_>) {
        let folders = folder_names(groups);

        self.folders.retain(|folder| folders.contains(folder));
        self.projects.retain(|folder, order| {
            let held = groups
                .iter()
                .find(|(held, _)| held == folder)
                .map(|(_, held)| names(held))
                .unwrap_or_default();

            order.retain(|name| held.contains(name));
            !order.is_empty()
        });
    }
}

/// The projects of the server on screen by folder, everywhere in the order the reader gave them.
pub fn in_order<'a>(projects: &'a [Project], cx: &App) -> Groups<'a> {
    held(cx).lay(projects)
}

pub fn folders_in_order(folders: &[String], cx: &App) -> Vec<String> {
    arranged(folders, &held(cx).folders)
}

fn rearrange(cx: &mut App, write: impl FnOnce(&mut Arrangement, &Groups<'_>)) {
    let Some(server) = active(cx) else {
        return;
    };
    let mut all = remembered(cx);
    let mut arrangement = all.remove(&server).unwrap_or_default();
    let projects = Snapshot::get(cx).read(cx).projects(Some(&server)).to_vec();
    let groups = arrangement.lay(&projects);

    if groups.is_empty() {
        return;
    }

    write(&mut arrangement, &groups);
    arrangement.prune(&groups);

    if arrangement != Arrangement::default() {
        all.insert(server, arrangement);
    }

    remember(cx, [(ORDER_KEY, json!(all))]);
    cx.refresh_windows();
}

pub fn move_folder(folder: &str, beside: &str, after: bool, cx: &mut App) {
    rearrange(cx, |arrangement, groups| {
        arrangement.folders = moved(
            &folder_names(groups),
            &folder.to_owned(),
            &beside.to_owned(),
            after,
        );
    });
}

fn siblings(folder: &str, groups: &Groups<'_>) -> Vec<String> {
    groups
        .iter()
        .find(|(held, _)| held == folder)
        .map(|(_, held)| names(held))
        .unwrap_or_default()
}

/// Among the projects of its own folder: changing folder moves files on the server, which no drag does.
pub fn move_project(folder: &str, name: &str, beside: &str, after: bool, cx: &mut App) {
    rearrange(cx, |arrangement, groups| {
        let held = siblings(folder, groups);
        let name = name.to_owned();

        if held.contains(&name) {
            arrangement.projects.insert(
                folder.to_owned(),
                moved(&held, &name, &beside.to_owned(), after),
            );
        }
    });
}

pub fn step_folder(folder: &str, by: isize, cx: &mut App) {
    let projects = shown(cx);
    let folders = folder_names(&in_order(&projects, cx));

    if let Some(beside) = neighbour(&folders, &folder.to_owned(), by).cloned() {
        move_folder(folder, &beside, by > 0, cx);
    }
}

pub fn step_project(folder: &str, name: &str, by: isize, cx: &mut App) {
    let projects = shown(cx);
    let held = siblings(folder, &in_order(&projects, cx));

    if let Some(beside) = neighbour(&held, &name.to_owned(), by).cloned() {
        move_project(folder, name, &beside, by > 0, cx);
    }
}

fn shown(cx: &App) -> Vec<Project> {
    Snapshot::get(cx)
        .read(cx)
        .projects(active(cx).as_deref())
        .to_vec()
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::demo;
    use crate::i18n::Locale;
    use crate::testing::{app, show_recording};

    fn show(dirs: &[(&str, &str)], cx: &mut App) {
        let mut snapshot = demo::recording("demo-atelier")
            .unwrap_or_else(|| panic!("no recording"))
            .snapshot;
        let model = snapshot.projects[0].clone();

        snapshot.projects = dirs
            .iter()
            .map(|(name, folder)| Project {
                name: (*name).to_owned(),
                dir: crate::views::project::folder::under(folder, name),
                ..model.clone()
            })
            .collect();
        Snapshot::get(cx).update(cx, |held, cx| held.show("demo-atelier", snapshot, cx));
    }

    fn laid(cx: &App) -> Vec<String> {
        let projects = shown(cx);

        in_order(&projects, cx)
            .into_iter()
            .map(|(folder, held)| format!("{folder}:{}", names(&held).join(",")))
            .collect()
    }

    const SORTED: [(&str, &str); 6] = [
        ("one", ""),
        ("two", ""),
        ("api", "acme"),
        ("web", "acme"),
        ("app", "beta"),
        ("site", "zeta"),
    ];

    #[gpui::test]
    fn folders_and_projects_keep_the_readers_order(cx: &mut TestAppContext) {
        cx.update(|cx| {
            app(Locale::En, cx);
            show(&SORTED, cx);

            move_folder("zeta", "acme", false, cx);
            move_project("acme", "web", "api", false, cx);
            step_project("", "one", 1, cx);

            assert_eq!(
                laid(cx),
                [":two,one", "zeta:site", "acme:web,api", "beta:app"]
            );

            step_folder("zeta", -1, cx);
            step_folder("zeta", 1, cx);
            assert_eq!(
                laid(cx),
                [":two,one", "acme:web,api", "zeta:site", "beta:app"]
            );
        });
    }

    #[gpui::test]
    fn what_is_new_comes_at_its_usual_place_and_what_is_gone_is_forgotten(cx: &mut TestAppContext) {
        cx.update(|cx| {
            app(Locale::En, cx);
            show(&SORTED, cx);
            move_folder("zeta", "acme", false, cx);
            move_project("acme", "web", "api", false, cx);

            let changed = [
                ("one", ""),
                ("api", "acme"),
                ("docs", "acme"),
                ("web", "zeta"),
                ("site", "zeta"),
                ("lab", "capa"),
                ("app", "beta"),
            ];

            show(&changed, cx);
            assert_eq!(
                laid(cx),
                [
                    ":one",
                    "zeta:web,site",
                    "acme:api,docs",
                    "beta:app",
                    "capa:lab"
                ]
            );

            step_folder("capa", -1, cx);
            assert_eq!(
                remembered(cx)["demo-atelier"],
                Arrangement {
                    folders: ["zeta", "acme", "capa", "beta"].map(str::to_owned).to_vec(),
                    projects: [("acme".to_owned(), vec!["api".to_owned()])].into(),
                }
            );
        });
    }

    #[gpui::test]
    fn an_empty_snapshot_erases_nothing_and_each_server_has_its_order(cx: &mut TestAppContext) {
        cx.update(|cx| {
            app(Locale::En, cx);
            show(&SORTED, cx);
            move_folder("zeta", "acme", false, cx);

            let before = laid(cx);

            show(&[], cx);
            step_folder("zeta", 1, cx);
            assert!(laid(cx).is_empty());

            show(&SORTED, cx);
            assert_eq!(laid(cx), before);

            show_recording("demo-labo", cx);
            Servers::get(cx).update(cx, |servers, cx| servers.activate("demo-labo", cx));
            assert_eq!(held(cx), Arrangement::default());
        });
    }

    #[gpui::test]
    fn a_project_never_changes_folder_here(cx: &mut TestAppContext) {
        cx.update(|cx| {
            app(Locale::En, cx);
            show(&SORTED, cx);

            let before = laid(cx);

            move_project("acme", "app", "api", true, cx);
            move_project("acme", "api", "site", true, cx);
            assert_eq!(laid(cx), before);
        });
    }
}
