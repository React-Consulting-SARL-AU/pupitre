mod browser;
mod bytes;
pub mod create_dialog;
mod editor;
#[cfg(test)]
pub(crate) mod fake;
mod list;
pub mod paths;
mod preview;
mod problem;
pub mod remote;
pub mod removals;
mod removals_panel;
mod row;
#[cfg(all(test, target_os = "macos"))]
mod screenshots;
mod search;
mod store;
mod syntax;
#[cfg(test)]
mod tests;
mod trail;

use std::rc::Rc;

use contract::Project;
use gpui::{AnyElement, App, AppContext, Entity, Global, IntoElement, ParentElement, Window};

use crate::i18n::t;
use crate::runtime::Runtime;
use crate::stores::navigation::{Navigation, ProjectTab, View};
use crate::stores::servers::Servers;
use crate::views::files::browser::FileBrowser;
use crate::views::files::removals::Removals;
use crate::views::files::removals_panel::RemovalsPanel;
use crate::views::files::store::Files;
use crate::views::scaffold::Screen;
use crate::views::transfers;

/// One browser per server, kept across visits so an edited buffer and the folder on screen survive.
struct Browsers(Vec<(String, Entity<FileBrowser>)>);

impl Global for Browsers {}

pub fn store(cx: &mut App) -> Entity<Files> {
    Files::get(cx, |cx| Rc::new(Runtime::client(cx)))
}

fn browser(server: &str, cx: &mut App) -> Entity<FileBrowser> {
    if let Some((_, held)) = cx
        .try_global::<Browsers>()
        .and_then(|browsers| browsers.0.iter().find(|(id, _)| id == server))
    {
        return held.clone();
    }

    let files = store(cx);
    let queue = transfers::queue(cx);
    let owned = server.to_owned();
    let browser = cx.new(|cx| FileBrowser::new(files, queue, owned, cx));

    if !cx.has_global::<Browsers>() {
        cx.set_global(Browsers(Vec::new()));
    }

    cx.global_mut::<Browsers>()
        .0
        .push((server.to_owned(), browser.clone()));

    browser
}

/// The deletions under way on every server, for the sidebar.
pub fn removals_panel(cx: &mut App) -> AnyElement {
    let removals = Removals::get(|cx| Rc::new(Runtime::client(cx)), cx);

    RemovalsPanel::get(removals, cx).into_any_element()
}

/// Electron's `FilesScreen`: the server's files from the agent's root, never a path this side chose.
pub fn screen(_: &mut Window, cx: &mut App) -> AnyElement {
    let server = Servers::get(cx).read(cx).server().cloned();
    let title = t(cx).files.screen_title;

    let Some(server) = server else {
        return Screen::new("files", title).into_any_element();
    };

    Screen::new("files", title)
        .eyebrow(server.name.clone())
        .fill()
        .child(rooted(&server.id, None, cx))
        .into_any_element()
}

/// Electron's `ProjectFiles`: the same browser, its root at the project's folder.
pub fn project_files(server: &str, project: &Project, cx: &mut App) -> AnyElement {
    rooted(server, Some(project.path.clone()), cx).into_any_element()
}

/// Back and forward walk the folders browsed first, while a screen shows the browser; false hands them to the shell.
pub fn walk(back: bool, cx: &mut App) -> bool {
    let navigation = Navigation::get(cx).read(cx);
    let showing = match navigation.view() {
        View::Files => true,
        View::Project => navigation
            .selection()
            .is_some_and(|project| navigation.project_tab(project) == ProjectTab::Files),
        _ => false,
    };

    if !showing {
        return false;
    }

    store(cx).update(cx, |files, cx| {
        if back {
            files.back(cx)
        } else {
            files.forward(cx)
        }
    })
}

/// The one store serves the server's tree and each project's: whichever screen shows it asks for its own root again.
fn rooted(server: &str, absolute_root: Option<String>, cx: &mut App) -> Entity<FileBrowser> {
    let files = store(cx);
    let wanted = (server.to_owned(), absolute_root);

    if files.read(cx).asked.as_ref() != Some(&wanted) {
        let (id, root) = wanted;

        cx.defer(move |cx| files.update(cx, |files, cx| files.open(id, root, cx)));
    }

    browser(server, cx)
}
