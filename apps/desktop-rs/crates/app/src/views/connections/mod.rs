//! The accounts this computer connects for the servers: tokens in the keychain vault, accounts named by their
//! provider, and the pieces the catalogue's configuration and installs read from them.

pub mod card;
pub mod descriptors;
pub mod held;
pub mod providers;
mod row;
pub mod store;

use std::rc::Rc;
use std::sync::Arc;

use gpui::{AnyElement, App, IntoElement, ParentElement, SharedString, Window};
use ui::Panel;

use crate::views::config::connection_block::{self, ConnectionCards};
use crate::views::connections::card::ConnectionCard;
use crate::views::connections::descriptors::{CONNECTIONS, descriptor_of};
use crate::views::connections::store::ConnectionsStore;
use crate::views::install::managed::{self, Connected};

/// Electron's `SettingsConnections`: every account but the bucket, which is set per server on its Backups page.
pub fn panel(window: &mut Window, cx: &mut App) -> AnyElement {
    Panel::new()
        .list()
        .children(
            CONNECTIONS
                .iter()
                .map(|descriptor| row::row(*descriptor, window, cx)),
        )
        .into_any_element()
}

struct Cards;

impl ConnectionCards for Cards {
    fn knows(&self, kind: &str) -> bool {
        descriptor_of(kind).is_some()
    }

    fn connected(&self, kind: &str, cx: &App) -> bool {
        ConnectionsStore::existing(cx).is_some_and(|store| store.read(cx).holds(kind))
    }

    fn card(&self, kind: &str, window: &mut Window, cx: &mut App) -> AnyElement {
        let Some(descriptor) = descriptor_of(kind) else {
            return gpui::Empty.into_any_element();
        };

        window
            .use_keyed_state(
                SharedString::from(format!("config-connection-card-{kind}")),
                cx,
                |window, cx| ConnectionCard::new(descriptor, true, window, cx),
            )
            .into_any_element()
    }

    fn zones(&self, cx: &mut App) -> Vec<SharedString> {
        let store = ConnectionsStore::get(cx);

        store.update(cx, |store, cx| store.load_zones(cx));
        store
            .read(cx)
            .zones
            .iter()
            .map(|zone| SharedString::from(zone.name.clone()))
            .collect()
    }
}

/// Hands the accounts to the configuration and to installs; called once at start, before any install.
pub fn provide(cx: &mut App) {
    let holder: Arc<dyn Connected> = ConnectionsStore::get(cx).read(cx).holder();

    managed::provide(holder, cx);
    connection_block::provide(Rc::new(Cards), cx);
}
