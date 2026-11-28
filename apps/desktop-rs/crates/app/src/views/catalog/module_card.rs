use gpui::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, relative,
};
use ui::{ActiveTheme, CheckBox, Inset, Panel, ServiceLogo, TypeExt};

use super::manifest::Module;
use super::store::Catalog;

/// One module of the catalogue: ticked, locked when the core needs it, greyed with the reason when out of reach.
pub fn module_card(
    module: &Module,
    selected: bool,
    reason: Option<String>,
    store: &Entity<Catalog>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let unreachable = reason.is_some() && !selected;
    let id = module.id.clone();
    let toggle = {
        let store = store.clone();
        let id = id.clone();

        move |cx: &mut App| store.update(cx, |store, cx| store.toggle(&id, cx))
    };
    let toggle_text = toggle.clone();

    let text = div()
        .id(format!("catalog-card-text-{id}"))
        .flex()
        .flex_1()
        .min_w_0()
        .items_start()
        .gap_3()
        .when(!(unreachable || module.mandatory), |text| {
            text.cursor_pointer()
                .on_click(move |_, _, cx| toggle_text(cx))
        })
        .child(ServiceLogo::new(Some(&module.id), module.name.clone(), 20.))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .font_ui()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(colors.ink)
                        .child(module.name.clone()),
                )
                .child(
                    div()
                        .font_ui()
                        .text_small()
                        .line_height(relative(1.625))
                        .text_color(colors.ink_3)
                        .child(module.summary.clone()),
                )
                .when_some(reason, |column, reason| {
                    column.child(
                        div()
                            .font_ui()
                            .text_small()
                            .line_height(relative(1.625))
                            .text_color(colors.warn)
                            .child(reason),
                    )
                }),
        );

    let card = Panel::new()
        .inset(Inset::Sm)
        .border_color(if selected {
            colors.line_strong
        } else {
            colors.line
        })
        .when(unreachable, |card| card.opacity(0.55))
        .child(
            div()
                .flex()
                .gap_3()
                .child(
                    div().pt_0p5().child(
                        CheckBox::new(
                            format!("catalog-check-{}", module.id),
                            module.name.clone(),
                            selected,
                        )
                        .disabled(unreachable)
                        .locked(module.mandatory)
                        .on_change(move |_, _, cx| toggle(cx)),
                    ),
                )
                .child(text),
        );

    div()
        .debug_selector(move || format!("catalog-module-{id}"))
        .child(card)
        .into_any_element()
}
