use contract::Service;
use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, svg,
};
use ui::scale::u;
use ui::{ActiveTheme, IconName, Label, Panel, ServiceLogo, StatePill, TypeExt};

use crate::format::service_facts;
use crate::i18n::{Strings, t};
use crate::looks::{Look, service_look, service_word, unconfigured_look};
use crate::stores::navigation::Navigation;

/// The catalogue's order (`MODULE_CATEGORIES`); a module of another prefix forms its own group after them.
const CATEGORIES: [&str; 7] = [
    "core", "runtime", "database", "ai", "editor", "exposure", "tool",
];

pub fn category_of(module: &str) -> &str {
    match module.split('.').next().unwrap_or_default() {
        "db" => "database",
        prefix => prefix,
    }
}

/// Electron's `groupByCategory`: the known categories first, in order, each only when it holds a service.
pub fn grouped(services: &[Service]) -> Vec<(String, Vec<&Service>)> {
    let mut groups: Vec<(String, Vec<&Service>)> = CATEGORIES
        .iter()
        .map(|category| ((*category).to_owned(), Vec::new()))
        .collect();

    for service in services {
        let category = category_of(&service.id);

        match groups.iter_mut().find(|(name, _)| name == category) {
            Some((_, held)) => held.push(service),
            None => groups.push((category.to_owned(), vec![service])),
        }
    }

    groups.retain(|(_, held)| !held.is_empty());
    groups
}

fn category_name(category: &str, strings: &Strings) -> String {
    let words = &strings.catalog;

    match category {
        "core" => words.category_core,
        "runtime" => words.category_runtime,
        "database" => words.category_database,
        "ai" => words.category_ai,
        "editor" => words.category_editor,
        "exposure" => words.category_exposure,
        "tool" => words.category_tool,
        other => other,
    }
    .to_owned()
}

fn row(service: &Service, cx: &App) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let id = service.id.clone();
    let (look, word): (Look, &str) = if service.configured == Some(false) {
        (unconfigured_look(), strings.state.service_unconfigured)
    } else {
        (
            service_look(service.state),
            service_word(strings, service.state),
        )
    };

    div()
        .id(ElementId::Name(
            format!("service-row-{}", service.id).into(),
        ))
        .flex()
        .w_full()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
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
            ElementId::Name(format!("service-state-{}", service.id).into()),
            look.shape,
            look.tone,
            word,
        ))
        .child(
            svg()
                .path(IconName::ChevronRight.path())
                .size(u(14.))
                .flex_none()
                .text_color(colors.ink_4),
        )
        .into_any_element()
}

/// Electron's `ServicesList`: one panel, a band per category, a row per service.
pub fn list(services: &[Service], cx: &App) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;

    Panel::new()
        .list()
        .children(grouped(services).into_iter().map(|(category, held)| {
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .bg(colors.raised)
                        .px_4()
                        .py(u(6.))
                        .border_b_1()
                        .border_color(colors.line)
                        .child(Label::new(category_name(&category, strings))),
                )
                .children(held.into_iter().enumerate().map(|(index, service)| {
                    div()
                        .when(index > 0, |line| {
                            line.border_t_1().border_color(colors.line)
                        })
                        .child(row(service, cx))
                }))
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(id: &str) -> Service {
        serde_json::from_value(serde_json::json!({ "id": id, "name": id, "state": "running" }))
            .unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn services_fall_in_the_catalogue_order_and_db_reads_as_database() {
        let services = [
            service("tool.rsync"),
            service("db.postgres"),
            service("runtime.node"),
            service("custom.thing"),
        ];
        let order: Vec<String> = grouped(&services)
            .into_iter()
            .map(|(category, _)| category)
            .collect();

        assert_eq!(order, ["runtime", "database", "tool", "custom"]);
    }
}
