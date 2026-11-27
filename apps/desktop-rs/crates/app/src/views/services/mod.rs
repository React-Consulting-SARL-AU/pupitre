mod account;
mod add;
mod credentials;
mod forward;
mod journal;
mod list;
mod panel;
mod removal;
mod routes;
mod store;
#[cfg(test)]
mod tests;

use gpui::{AnyElement, App, IntoElement, ParentElement, Window, div};
use ui::{Button, ButtonVariant, EmptyState, IconName, Panel};

use crate::i18n::t;
use crate::stores::navigation::Navigation;
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::scaffold::Screen;

pub use store::ServicesStore;

/// The services of the machine; a service's page when the navigation names one; the add flow when asked.
pub fn screen(window: &mut Window, cx: &mut App) -> AnyElement {
    let store = ServicesStore::get(cx);

    if let Some(module) = Navigation::get(cx).read(cx).service().map(str::to_owned) {
        return panel::panel(&module, &store, window, cx);
    }

    if store.read(cx).adding() {
        return add::add_flow(&store, window, cx);
    }

    let strings = t(cx);
    let words = &strings.services;
    let servers = Servers::get(cx).read(cx);
    let active = servers.active().map(str::to_owned);
    let name = servers.server().map_or_else(
        || words.screen_fallback_name.to_owned(),
        |server| server.name.clone(),
    );
    let services = Snapshot::get(cx)
        .read(cx)
        .of(active.as_deref())
        .map(|snapshot| snapshot.services.clone())
        .unwrap_or_default();

    let add = |id: &'static str| {
        let opener = store.clone();

        Button::new(id, words.screen_add)
            .icon(IconName::Plus)
            .on_click(move |_, _, cx| opener.update(cx, |store, cx| store.set_adding(true, cx)))
    };

    let body = if services.is_empty() {
        Panel::new()
            .child(
                EmptyState::new(words.screen_empty_title)
                    .icon(IconName::Boxes)
                    .action(add("services-empty-add")),
            )
            .into_any_element()
    } else {
        list::list(&services, cx)
    };

    Screen::new("services", words.screen_title)
        .eyebrow(name)
        .action(add("services-add").variant(ButtonVariant::Inverse))
        .child(div().child(body))
        .into_any_element()
}
