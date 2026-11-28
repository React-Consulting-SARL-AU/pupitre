use contract::schema::TunnelSyncResultRoutesItem;
use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, div};
use ui::{ActiveTheme, Button, ButtonSize, IconName, Panel, Section, TypeExt};

use crate::i18n::t;
use crate::views::scaffold::refused;
use crate::views::services::store::ServicesStore;

fn route(route: &TunnelSyncResultRoutesItem, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;

    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .font_data()
                .text_small()
                .text_color(colors.ink)
                .child(route.hostname.clone()),
        )
        .child(
            div()
                .font_data()
                .text_small()
                .text_color(colors.ink_3)
                .child(route.service.clone()),
        )
        .children(
            route
                .project
                .clone()
                .map(|project| div().text_small().text_color(colors.ink_3).child(project)),
        )
        .into_any_element()
}

/// Electron's `ServiceRoutes`: on the exposure module's page, the names its tunnel serves.
pub fn routes(store: &Entity<ServicesStore>, cx: &App) -> Option<AnyElement> {
    let held = store.read(cx);
    let tunnel = held.exposure()?;
    let words = &t(cx).services;
    let colors = cx.theme().colors;
    let syncer = store.clone();

    let body = if tunnel.routes.is_empty() {
        div()
            .text_small()
            .text_color(colors.ink_3)
            .child(words.routes_none)
            .into_any_element()
    } else {
        Panel::new()
            .list()
            .children(tunnel.routes.iter().map(|held| route(held, cx)))
            .into_any_element()
    };

    Some(
        Section::new(words.routes_title)
            .action(
                Button::new("service-routes-sync", words.routes_sync)
                    .icon(IconName::RefreshCw)
                    .size(ButtonSize::Sm)
                    .loading(held.syncing())
                    .on_click(move |_, _, cx| {
                        syncer.update(cx, |store, cx| store.sync_routes(cx));
                    }),
            )
            .children(
                held.tunnel_problem()
                    .map(|problem| refused("service-routes-refused", problem, cx)),
            )
            .child(body)
            .into_any_element(),
    )
}
