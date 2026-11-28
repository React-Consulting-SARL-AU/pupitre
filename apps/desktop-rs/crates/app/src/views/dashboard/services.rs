use contract::Service;
use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div,
};
use ui::scale::u;
use ui::tokens::{RADIUS_MD, SPACE_GUTTER};
use ui::{
    ActiveTheme, Button, EmptyState, IconName, Panel, ServiceLogo, StatePill, TypeExt, with_tooltip,
};

use crate::format::service_facts;
use crate::i18n::{fill, t};
use crate::looks::{service_look, service_word};
use crate::stores::navigation::{Navigation, View};
use crate::views::services::ServicesStore;

/// Electron's `DashboardServices`: what runs continuously on the machine, each a way into its page.
pub fn services(services: &[Service], window: &mut Window, cx: &mut App) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let running: Vec<&Service> = services
        .iter()
        .filter(|service| service.runs == Some(true))
        .collect();

    if running.is_empty() {
        let add = Button::new("dashboard-add-service", strings.services.screen_add)
            .icon(IconName::Plus)
            .on_click(|_, _, cx| {
                Navigation::get(cx)
                    .update(cx, |navigation, cx| navigation.go_to(View::Services, cx));
                ServicesStore::get(cx).update(cx, |store, cx| store.set_adding(true, cx));
            });

        return Panel::new()
            .child(
                EmptyState::new(strings.dashboard.services_empty_title)
                    .icon(IconName::Boxes)
                    .action(add),
            )
            .into_any_element();
    }

    let mut cards = Vec::with_capacity(running.len());

    for service in running {
        let id = service.id.clone();
        let element = ElementId::Name(format!("dashboard-service-{}", service.id).into());
        let look = service_look(service.state);
        let card = div()
            .id(element.clone())
            .flex()
            .min_w_0()
            .items_center()
            .gap_3()
            .px_4()
            .py(u(14.))
            .rounded(u(RADIUS_MD))
            .border_1()
            .border_color(colors.line)
            .bg(colors.surface)
            .cursor_pointer()
            .hover(|style| style.bg(colors.raised))
            .on_click(move |_, _, cx| {
                Navigation::get(cx).update(cx, |navigation, cx| navigation.open_service(&id, cx));
            })
            .child(ServiceLogo::new(
                Some(&service.id),
                service.name.clone(),
                20.,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_control()
                            .text_color(colors.ink)
                            .child(service.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_data()
                            .text_caption()
                            .text_color(colors.ink_3)
                            .child(service_facts(service.version.as_deref(), service.port)),
                    ),
            )
            .child(StatePill::new(
                ElementId::Name(format!("dashboard-service-state-{}", service.id).into()),
                look.shape,
                look.tone,
                service_word(strings, service.state),
            ));

        cards.push(with_tooltip(
            card,
            &element,
            fill(strings.dashboard.services_open, &[("name", &service.name)]).into(),
            window,
            cx,
        ));
    }

    div()
        .grid()
        .grid_cols(2)
        .gap(u(SPACE_GUTTER))
        .children(cards)
        .into_any_element()
}
