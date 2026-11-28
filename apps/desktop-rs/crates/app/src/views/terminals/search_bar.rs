use gpui::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use terminal::search::Direction;
use terminal::view::TerminalView;
use ui::scale::u;
use ui::{ActiveTheme, ButtonVariant, IconButton, IconName, TextField, TypeExt};

use crate::i18n::{fill, t};
use crate::views::terminals::store::Terminals;

/// Plain text, case ignored; Enter goes to the next match, Shift-Enter back, Escape closes.
pub fn search_bar(
    view: &Entity<TerminalView>,
    store: &Entity<Terminals>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let input = store.update(cx, |store, cx| store.search_input(window, cx))?;
    let strings = t(cx);
    let words = &strings.terminals;
    let colors = cx.theme().colors;
    let search = view.read(cx).search();
    let count = (!search.query().is_empty()).then(|| match (search.count(), search.position()) {
        (0, _) => words.search_none.to_owned(),
        (count, position) => fill(
            words.search_count,
            &[
                ("count", &count.to_string()),
                ("index", &position.unwrap_or(1).to_string()),
            ],
        ),
    });
    let step = |direction: Direction| {
        let view = view.clone();

        move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut App| {
            view.update(cx, |view, cx| view.search_step(direction, cx));
        }
    };
    let closer = store.clone();
    let escape = store.clone();

    Some(
        div()
            .debug_selector(|| "terminal-search-bar".to_owned())
            .absolute()
            .top_2()
            .right_3()
            .flex()
            .items_center()
            .gap_0p5()
            .rounded_md()
            .border_1()
            .border_color(colors.line)
            .bg(colors.surface)
            .shadow(cx.theme().overlay.clone())
            .p_1()
            .on_key_down(move |event, window, cx| {
                if event.keystroke.key == "escape" {
                    escape.update(cx, |store, cx| store.close_search(window, cx));
                    cx.stop_propagation();
                }
            })
            .child(div().w(u(208.)).child(TextField::line(&input)))
            .when_some(count, |bar, count| {
                bar.child(
                    div()
                        .px_1()
                        .font_data()
                        .text_caption()
                        .text_color(colors.ink_3)
                        .whitespace_nowrap()
                        .child(count),
                )
            })
            .child(
                IconButton::new(
                    "terminal-search-previous",
                    IconName::ChevronUp,
                    words.search_previous,
                )
                .variant(ButtonVariant::Discreet)
                .glyph(12.)
                .on_click(step(Direction::Previous)),
            )
            .child(
                IconButton::new(
                    "terminal-search-next",
                    IconName::ChevronDown,
                    words.search_next,
                )
                .variant(ButtonVariant::Discreet)
                .glyph(12.)
                .on_click(step(Direction::Next)),
            )
            .child(
                IconButton::new("terminal-search-close", IconName::X, words.search_close)
                    .variant(ButtonVariant::Discreet)
                    .glyph(12.)
                    .on_click(move |_, window, cx| {
                        closer.update(cx, |store, cx| store.close_search(window, cx));
                    }),
            )
            .into_any_element(),
    )
}
