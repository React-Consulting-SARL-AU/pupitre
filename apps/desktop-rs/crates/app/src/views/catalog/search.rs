use gpui::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, ParentElement, Styled, div,
    prelude::FluentBuilder,
};
use gpui_base::input::InputState;
use ui::{ActiveTheme, ButtonVariant, FieldText, Icon, IconButton, IconName, TextField, TypeExt};

use crate::i18n::{self, t};

/// The search over the catalogue: what it found while a phrase is typed, and the way back to everything.
pub fn search(query: &Entity<InputState>, typed: &str, found: usize, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let words = &t(cx).catalog;
    let searching = !typed.trim().is_empty();
    let cleared = query.clone();

    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div().flex_1().min_w_0().child(
                TextField::line(query)
                    .text(FieldText::Prose)
                    .prefix(Icon::new(IconName::Search, colors.ink_4)),
            ),
        )
        .when(searching, |row| {
            row.child(
                div()
                    .debug_selector(|| "catalog-search-found".to_owned())
                    .flex_none()
                    .font_ui()
                    .text_small()
                    .text_color(colors.ink_3)
                    .child(i18n::locale(cx).plural(words.search_found, found)),
            )
            .child(
                IconButton::new("catalog-search-clear", IconName::X, words.search_clear)
                    .variant(ButtonVariant::Discreet)
                    .on_click(move |_, window, cx| {
                        cleared.update(cx, |query, cx| query.set_value("", window, cx));
                    }),
            )
        })
        .into_any_element()
}
