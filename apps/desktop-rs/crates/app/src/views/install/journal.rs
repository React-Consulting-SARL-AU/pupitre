use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Styled, div, relative,
};
use ui::scale::u;
use ui::{ActiveTheme, Details, Inset, Panel, ScrollArea, TypeExt};

use crate::i18n::{self, t};

const MAX_HEIGHT: f32 = 288.;

/// The agent's lines, folded, in the order they came; nothing at all while there is nothing to read.
pub fn journal(lines: &[String], cx: &App) -> Option<AnyElement> {
    if lines.is_empty() {
        return None;
    }

    let colors = cx.theme().colors;
    let label = i18n::locale(cx).plural(t(cx).install.journal_lines, lines.len());

    Some(
        Panel::new()
            .inset(Inset::Sm)
            .child(
                Details::new("install-journal", label).child(
                    div()
                        .debug_selector(|| "install-journal-lines".to_owned())
                        .mt_1()
                        .max_h(u(MAX_HEIGHT))
                        .border_t_1()
                        .border_color(colors.line)
                        .bg(colors.sunken)
                        .child(
                            ScrollArea::new("install-journal-scroll").child(
                                div()
                                    .px_4()
                                    .py_3()
                                    .font_data()
                                    .text_small()
                                    .line_height(relative(1.625))
                                    .text_color(colors.ink_3)
                                    .child(lines.join("\n")),
                            ),
                        ),
                ),
            )
            .into_any_element(),
    )
}
