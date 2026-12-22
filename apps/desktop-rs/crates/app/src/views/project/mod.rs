mod address_forward;
mod addresses;
mod branches;
mod config;
mod config_view;
mod diff_view;
pub(crate) mod dns;
pub(crate) mod editors;
mod env;
pub(crate) mod fields;
pub(crate) mod folder;
mod git_state;
#[cfg(test)]
pub(crate) mod harsh;
mod overview;
mod patch;
pub(crate) mod ports;
pub(crate) mod process_card;
mod process_row;
pub(crate) mod processes;
mod screen;
pub(crate) mod share;
pub(crate) mod shortcuts;
#[cfg(all(test, target_os = "macos"))]
mod shots;
mod store;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use gpui::{AnyElement, App, AppContext, Entity, Global, IntoElement, Window, div};

use crate::runtime::Runtime;
use crate::stores::navigation::Navigation;
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;

#[cfg(test)]
pub use store::Gesture;
pub use store::ProjectPage;

/// One page per project per server, kept across visits so its git reading and drafts survive.
#[derive(Default)]
struct Pages(HashMap<(String, String), Entity<ProjectPage>>);

impl Global for Pages {}

pub fn screen(_: &mut Window, cx: &mut App) -> AnyElement {
    page(cx).map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
}

/// The page of the project on screen, made on its first visit.
pub fn page(cx: &mut App) -> Option<Entity<ProjectPage>> {
    let server = Servers::get(cx).read(cx).active()?.to_owned();
    let name = Navigation::get(cx).read(cx).selection()?.to_owned();

    Snapshot::get(cx).read(cx).project(Some(&server), &name)?;

    let key = (server.clone(), name.clone());

    if let Some(page) = cx.default_global::<Pages>().0.get(&key) {
        return Some(page.clone());
    }

    let client = Runtime::client(cx);
    let page = cx.new(|cx| ProjectPage::new(client, server, name, cx));

    cx.global_mut::<Pages>().0.insert(key, page.clone());

    Some(page)
}
