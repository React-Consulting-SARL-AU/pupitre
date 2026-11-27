mod attach;
mod processes;
#[cfg(all(test, target_os = "macos"))]
mod screenshots;
mod sessions;
mod store;

use gpui::{AnyElement, App, IntoElement, ParentElement, Window};

pub use store::Activity;

use crate::i18n::t;
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::activity::attach::attached;
use crate::views::activity::processes::processes;
use crate::views::activity::sessions::sessions;
use crate::views::scaffold::{Screen, refused};

pub fn screen(_: &mut Window, cx: &mut App) -> AnyElement {
    let store = Activity::get(cx);
    let attached = attached(cx);
    let servers = Servers::get(cx).read(cx);
    let server = servers.active().map(str::to_owned);
    let eyebrow = servers
        .server()
        .map(|server| server.name.clone())
        .unwrap_or_default();
    let held = Snapshot::get(cx)
        .read(cx)
        .of(server.as_deref())
        .map(|snapshot| snapshot.sessions.clone())
        .unwrap_or_default();

    let problem = store.read(cx).problem.as_ref().map(|problem| {
        let dismisser = store.clone();

        refused("activity-problem", problem, cx).dismiss(t(cx).common.hide, move |_, cx| {
            dismisser.update(cx, |activity, cx| activity.dismiss_problem(cx));
        })
    });

    let mut screen = Screen::new("activity", t(cx).activity.title).eyebrow(eyebrow);

    if let Some(problem) = problem {
        screen = screen.notice(problem);
    }

    screen
        .child(processes(&store, cx))
        .child(sessions(&store, &held, &attached, cx))
        .into_any_element()
}
