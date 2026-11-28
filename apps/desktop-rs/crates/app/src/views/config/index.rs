use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder,
};
use ui::scale::u;
use ui::tokens::RADIUS_MD;
use ui::{ActiveTheme, StatusDot, StatusShape, Tone, TypeExt};

use super::screen::ConfigScreen;
use crate::views::catalog::validate::Problem;

impl ConfigScreen {
    /// The chosen services: a strike once a refusal shows, a filled dot once nothing is left to answer.
    pub(super) fn index(
        &self,
        names: &[(String, String)],
        current: Option<usize>,
        left: &[Problem],
        shown: &[Problem],
        column: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let entries = names.iter().enumerate().map(|(position, (id, name))| {
            let wrong = shown.iter().any(|one| &one.module == id);
            let done = !left.iter().any(|one| &one.module == id);
            let open = current == Some(position);
            let shape = if wrong {
                StatusShape::Struck
            } else if done {
                StatusShape::Filled
            } else {
                StatusShape::Empty
            };
            let tone = if wrong { Tone::Danger } else { Tone::Neutral };
            let picked = id.clone();
            let selector = format!("config-index-{id}");

            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector.clone())
                .flex()
                .flex_none()
                .items_center()
                .gap(u(10.))
                .px_2()
                .py_1p5()
                .rounded(u(RADIUS_MD))
                .cursor_pointer()
                .font_ui()
                .text_small()
                .text_color(colors.ink_3)
                .hover(|entry| entry.bg(colors.raised).text_color(colors.ink))
                .when(open, |entry| {
                    entry
                        .bg(colors.raised)
                        .text_color(colors.ink)
                        .font_weight(gpui::FontWeight::MEDIUM)
                })
                .on_click(cx.listener(move |screen, _, _, cx| screen.show(&picked, cx)))
                .child(StatusDot::new(shape, tone).size(9.))
                .child(div().min_w_0().truncate().child(name.clone()))
        });

        div()
            .flex()
            .gap_0p5()
            .when(column, |nav| nav.flex_col())
            .when(!column, |nav| nav.flex_wrap())
            .children(entries)
            .into_any_element()
    }
}
