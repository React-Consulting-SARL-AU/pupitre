use gpui::{AnyElement, App, Entity, IntoElement, SharedString, Window};

use crate::i18n::t;
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::install::flow::{AddFlow, AddFlowEvent, AddLabels};
use crate::views::services::store::ServicesStore;

/// Electron's `ServicesAddFlow`, held by the element: leaving the services drops it, the next visit starts fresh.
pub fn add_flow(store: &Entity<ServicesStore>, window: &mut Window, cx: &mut App) -> AnyElement {
    let words = &t(cx).services;
    let servers = Servers::get(cx).read(cx);
    let Some(server) = servers.active().map(str::to_owned) else {
        return gpui::Empty.into_any_element();
    };
    let server_name = servers
        .server()
        .map(|server| SharedString::from(server.name.clone()));
    let installed: Vec<String> = Snapshot::get(cx)
        .read(cx)
        .of(Some(&server))
        .map(|snapshot| {
            snapshot
                .services
                .iter()
                .map(|service| service.id.clone())
                .collect()
        })
        .unwrap_or_default();
    let labels = AddLabels {
        quit: words.add_quit.into(),
        submit: words.add_submit.into(),
        replay: words.add_replay.into(),
    };
    let closer = store.clone();

    window
        .use_keyed_state("services-add-flow", cx, move |window, cx| {
            cx.subscribe_self(move |_, event: &AddFlowEvent, cx| match event {
                AddFlowEvent::Done => {
                    closer.update(cx, |store, cx| store.set_adding(false, cx));
                }
            })
            .detach();

            AddFlow::new(&server, server_name, installed, labels, window, cx)
        })
        .into_any_element()
}
