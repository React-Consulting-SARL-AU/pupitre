mod row;
#[cfg(all(test, target_os = "macos"))]
mod screenshots;
#[cfg(test)]
mod tests;

use contract::ports::{PortSpan, ReservedPort, reserved_ports};
use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, Window, div};
use ui::{ActiveTheme, EmptyState, IconName, Panel, Section, TypeExt};

use crate::i18n::{fill, locale, t};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::ports::row::row;
use crate::views::scaffold::{Screen, filter_field};

pub(crate) const ROW: &str = "port-row";

fn numbers(first: u16, last: u16) -> String {
    if last > first {
        format!("{first}–{last}")
    } else {
        first.to_string()
    }
}

/// A number finds the span it falls in; words find the project, the process, the route or the service.
fn matches(one: &ReservedPort, wanted: &str) -> bool {
    if wanted.is_empty() {
        return true;
    }

    if let Ok(port) = wanted.parse::<u16>()
        && (one.port..=one.last()).contains(&port)
    {
        return true;
    }

    [
        Some(one.port.to_string()),
        Some(one.holder()),
        one.route.clone(),
        one.service.clone(),
    ]
    .into_iter()
    .flatten()
    .any(|text| text.to_lowercase().contains(wanted))
}

fn free(span: PortSpan, cx: &App) -> AnyElement {
    div()
        .text_small()
        .text_color(cx.theme().colors.ink_3)
        .child(fill(
            t(cx).ports.next_free,
            &[("ports", &numbers(span.port, span.last_port))],
        ))
        .into_any_element()
}

/// Every port the projects and the services of this server reserve, read off the snapshot alone.
pub fn screen(window: &mut Window, cx: &mut App) -> AnyElement {
    let words = &t(cx).ports;
    let (field, wanted) = filter_field("ports-filter", words.filter, window, cx);
    let servers = Servers::get(cx).read(cx);
    let name = servers
        .server()
        .map(|server| server.name.clone())
        .unwrap_or_default();
    let reserved = Snapshot::get(cx)
        .read(cx)
        .of(servers.active())
        .map(|snapshot| reserved_ports(&snapshot.projects, &snapshot.services));

    let mut screen = Screen::new("ports", words.title).eyebrow(name);

    let Some(reserved) = reserved else {
        return screen.into_any_element();
    };

    if let Some(span) = reserved.next_free {
        screen = screen.description(free(span, cx));
    }

    if reserved.ports.is_empty() {
        return screen
            .child(
                Panel::new().child(
                    EmptyState::new(words.empty)
                        .icon(IconName::EthernetPort)
                        .detail(words.empty_detail),
                ),
            )
            .into_any_element();
    }

    let conflicts = reserved
        .ports
        .iter()
        .filter(|one| one.in_conflict())
        .count();
    let rows: Vec<AnyElement> = reserved
        .ports
        .iter()
        .enumerate()
        .filter(|(_, one)| matches(one, &wanted))
        .map(|(index, one)| row(index, one, cx))
        .collect();
    let colors = cx.theme().colors;

    let mut section = Section::new(words.reserved).action(field);

    if conflicts > 0 {
        section = section.aside(
            div()
                .text_caption()
                .text_color(colors.warn)
                .child(locale(cx).plural(words.conflicts, conflicts)),
        );
    }

    let body = if rows.is_empty() {
        div()
            .text_small()
            .text_color(colors.ink_3)
            .child(words.unmatched)
            .into_any_element()
    } else {
        Panel::new().list().children(rows).into_any_element()
    };

    screen.child(section.child(body)).into_any_element()
}
