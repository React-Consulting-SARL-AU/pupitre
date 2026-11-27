mod list;
mod name_dialog;
mod outcome;
mod page;
mod platform;
mod status;
mod store;
#[cfg(test)]
mod tests;
mod words;

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{AnyElement, App, AppContext, Entity, Global, IntoElement, Window, div};

use crate::runtime::{Runtime, Source};
use crate::stores::servers::Servers;
use crate::views::backups::platform::DemoPlatform;
use crate::views::backups::store::{BackupsPage, Platform};

/// One page per server, kept across visits so a run in progress and its steps survive.
#[derive(Default)]
struct Pages(HashMap<String, Entity<BackupsPage>>);

impl Global for Pages {}

/// The console's list; only the demo has one until the app holds a session with the console.
struct Console(Option<Rc<dyn Platform>>);

impl Global for Console {}

pub fn screen(_: &mut Window, cx: &mut App) -> AnyElement {
    page(cx).map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
}

fn page(cx: &mut App) -> Option<Entity<BackupsPage>> {
    let server = Servers::get(cx).read(cx).active()?.to_owned();

    if let Some(page) = cx.default_global::<Pages>().0.get(&server) {
        return Some(page.clone());
    }

    let client = Runtime::client(cx);
    let platform = console(cx);
    let page = cx.new(|cx| BackupsPage::new(client, platform, server.clone(), cx));

    cx.global_mut::<Pages>().0.insert(server, page.clone());

    Some(page)
}

fn console(cx: &mut App) -> Option<Rc<dyn Platform>> {
    if !cx.has_global::<Console>() {
        let platform: Option<Rc<dyn Platform>> = match Runtime::get(cx).source {
            Source::Demo => Some(Rc::new(DemoPlatform::new())),
            Source::Electron(_) | Source::Own(_) => None,
        };

        cx.set_global(Console(platform));
    }

    cx.global::<Console>().0.clone()
}
