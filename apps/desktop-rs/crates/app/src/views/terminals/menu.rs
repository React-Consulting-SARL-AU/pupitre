use gpui::{AnyElement, App, ClipboardItem, Entity, Focusable, IntoElement};
use terminal::mouse::reporting;
use terminal::shortcuts::chord_label;
use terminal::tab::TerminalTab;
use ui::{ContextMenu, IconName, MenuItem};

use crate::i18n::t;
use crate::views::terminals::store::Terminals;

const COPY: &str = "copy";
const PASTE: &str = "paste";
const SELECT_ALL: &str = "selectAll";
const SEARCH: &str = "search";
const COPY_ALL: &str = "copyAll";
const CLEAR: &str = "clear";

/// The right-click menu of a terminal; a program that reads the mouse keeps the right click unless Option is held.
pub fn terminal_menu(
    id: &str,
    tab: &Entity<TerminalTab>,
    store: &Entity<Terminals>,
    target: AnyElement,
    cx: &App,
) -> AnyElement {
    let view = tab.read(cx).view().clone();
    let pressed = view.clone();
    let words = &t(cx).terminals;
    let chord = chord_label(cfg!(target_os = "macos"));
    let selected = view.read(cx).selected_text().is_some();
    let tab = tab.clone();
    let store = store.clone();
    let terminal = id.to_owned();

    ContextMenu::new(format!("terminal-menu-{id}"), target)
        .fill()
        .opens_when(move |event, cx| {
            event.modifiers.alt || !reporting(pressed.read(cx).screen().mode())
        })
        .item(
            MenuItem::new(COPY, words.menu_copy)
                .icon(IconName::Copy)
                .detail(format!("{chord}C"))
                .disabled(!selected),
        )
        .item(
            MenuItem::new(PASTE, words.menu_paste)
                .icon(IconName::ClipboardPaste)
                .detail(format!("{chord}V")),
        )
        .item(MenuItem::new(SELECT_ALL, words.menu_select_all).icon(IconName::SquareDashedText))
        .item(
            MenuItem::new(SEARCH, words.menu_search)
                .icon(IconName::Search)
                .detail(format!("{chord}F"))
                .parted(true),
        )
        .item(MenuItem::new(COPY_ALL, words.status_copy_all).icon(IconName::ClipboardCopy))
        .item(
            MenuItem::new(CLEAR, words.menu_clear)
                .icon(IconName::Eraser)
                .detail(format!("{chord}K"))
                .parted(true),
        )
        .on_pick(move |action, window, cx| {
            let view = tab.read(cx).view().clone();

            match action.as_ref() {
                COPY => view.update(cx, |view, cx| view.copy(cx)),
                PASTE => view.update(cx, |view, cx| view.paste(cx)),
                SELECT_ALL => view.update(cx, |view, cx| view.select_all(cx)),
                SEARCH => store.update(cx, |store, cx| {
                    store.toggle_search(&terminal, view.clone(), cx)
                }),
                COPY_ALL => {
                    let text = view.read(cx).screen().text();

                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                _ => tab.update(cx, |tab, cx| tab.clear(cx)),
            }

            if action.as_ref() != SEARCH {
                window.focus(&view.focus_handle(cx), cx);
            }
        })
        .into_any_element()
}
