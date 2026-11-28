//! A server's Backups page: the setup wizard, then the overview, frequency, content and destination panes; the
//! revert to a backup; and the restore pieces the onboarding embeds.

pub mod card;
pub mod connect;
pub mod connection;
pub mod console;
mod destination;
mod list;
mod name_dialog;
mod outcome;
mod page;
mod phrase;
pub mod problem;
pub mod restore;
pub mod restore_flow;
pub mod restore_view;
mod revert;
#[cfg(all(test, target_os = "macos"))]
mod screenshots;
mod settings;
mod setup;
mod setup_fields;
mod status;
mod storage_form;
pub mod store;
#[cfg(test)]
mod tests;
pub mod words;

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{AnyElement, App, AppContext, Entity, Global, IntoElement, Window, div};

use crate::runtime::{Runtime, Source};
use crate::stores::account::AccountArea;
use crate::stores::account::console::AccountConsole;
use crate::stores::servers::Servers;
use crate::views::backups::console::{Console, DemoConsole};
use crate::views::backups::store::BackupsPage;

/// One page per server, kept across visits so a run in progress and its steps survive.
#[derive(Default)]
struct Pages(HashMap<String, Entity<BackupsPage>>);

impl Global for Pages {}

/// The console's backups: the demo's recording, or the signed-in account's.
struct Held(Arc<dyn Console>);

impl Global for Held {}

pub fn screen(_: &mut Window, cx: &mut App) -> AnyElement {
    page(cx).map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
}

fn page(cx: &mut App) -> Option<Entity<BackupsPage>> {
    let server = Servers::get(cx).read(cx).active()?.to_owned();

    if let Some(page) = cx.default_global::<Pages>().0.get(&server) {
        return Some(page.clone());
    }

    let client = Runtime::client(cx);
    let console = console(cx);
    let page = cx.new(|cx| BackupsPage::new(client, console, server.clone(), cx));

    cx.global_mut::<Pages>().0.insert(server, page.clone());

    Some(page)
}

pub fn console(cx: &mut App) -> Option<Arc<dyn Console>> {
    if !cx.has_global::<Held>() {
        let console: Arc<dyn Console> = match Runtime::get(cx).source {
            Source::Demo => Arc::new(DemoConsole::new()),
            Source::Electron(_) | Source::Own(_) => {
                let account = AccountArea::get(cx).read(cx).platform();

                Arc::new(AccountConsole::new(
                    account,
                    Runtime::get(cx).servers.clone(),
                ))
            }
        };

        cx.set_global(Held(console));
    }

    Some(cx.global::<Held>().0.clone())
}
