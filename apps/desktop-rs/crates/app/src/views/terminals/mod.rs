mod agents;
mod console;
mod console_view;
mod dot;
mod menu;
mod pane;
mod search_bar;
mod status_bar;
mod store;
mod tabs;

use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, Window, div};
use terminal::run::TabKind;
use ui::{Button, ButtonVariant, EmptyState, IconName};

use crate::i18n::t;
use crate::stores::servers::Servers;
use crate::views::scaffold::Screen;

pub use agents::{open_first_agent, project_agents};
#[cfg(test)]
pub use console::ConsoleTarget;
pub use console::Consoles;
pub use console_view::project_console;
pub use dot::{agent_dot, state_word};
pub use store::{RenamedIn, Row, TerminalInfo, Terminals, group_key};
pub use tabs::name_field;

const SHELL: [TabKind; 1] = [TabKind::Shell];

/// The server's own terminals, outside any project.
pub fn screen(window: &mut Window, cx: &mut App) -> AnyElement {
    let store = Terminals::get(cx);
    let strings = t(cx);
    let server = Servers::get(cx)
        .read(cx)
        .server()
        .map(|server| server.name.clone())
        .unwrap_or_default();
    let body = if store.read(cx).group(None, Row::Shell).is_empty() {
        let opener = store.clone();

        div()
            .flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(
                EmptyState::new(strings.app.terminals_empty_title)
                    .icon(IconName::SquareTerminal)
                    .action(
                        Button::new("terminal-first", strings.app.terminals_empty_action)
                            .icon(IconName::Plus)
                            .variant(ButtonVariant::Inverse)
                            .on_click(move |_, _, cx| {
                                opener.update(cx, |store, cx| {
                                    store.open(None, TabKind::Shell, None, cx);
                                });
                            }),
                    ),
            )
            .into_any_element()
    } else {
        tabs::tabs(None, Row::Shell, &SHELL, &store, window, cx)
    };

    Screen::new("terminals", strings.app.terminals_title)
        .eyebrow(server)
        .fill()
        .child(body)
        .into_any_element()
}

/// A project's Terminals tab; its first shell opens on arrival.
pub fn project_terminals(project: &str, window: &mut Window, cx: &mut App) -> AnyElement {
    let store = Terminals::get(cx);

    store.update(cx, |store, cx| store.open_on_arrival(project, cx));
    tabs::tabs(Some(project), Row::Shell, &SHELL, &store, window, cx)
}

#[cfg(test)]
mod tests;
