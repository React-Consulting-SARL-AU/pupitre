use std::f32::consts::FRAC_PI_2;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Transformation, Window, div, prelude::FluentBuilder,
    radians, relative, svg,
};
use ui::scale::u;
use ui::{ActiveTheme, IconName, ServiceLogo, StatusDot, StatusShape, Tone, TypeExt};

use crate::i18n::t;
use crate::views::connections::card::ConnectionCard;
use crate::views::connections::descriptors::Descriptor;
use crate::views::connections::store::{ConnectionsStore, Status};

const LOGO: f32 = 20.;

/// Electron's `ConnectionRow`: the account and its state on one line, its card unfolded under it.
pub fn row(descriptor: Descriptor, window: &mut Window, cx: &mut App) -> AnyElement {
    let theme = cx.theme().clone();
    let colors = theme.colors;
    let strings = t(cx);
    let words = descriptor.words(strings);
    let kind = descriptor.kind;
    let status = ConnectionsStore::get(cx).read(cx).status(kind);
    let open = window.use_keyed_state(
        SharedString::from(format!("connection-row-open-{kind}")),
        cx,
        |_, _| false,
    );
    let unfolded = *open.read(cx);
    let (connected, state) = match &status {
        Status::Connected { account, .. } => (
            true,
            account.as_ref().map_or_else(
                || strings.connections.held.to_owned(),
                |account| account.name.clone(),
            ),
        ),
        Status::Absent => (false, strings.connections.state_off.to_owned()),
    };
    let dot = StatusDot::new(
        if connected {
            StatusShape::Filled
        } else {
            StatusShape::Empty
        },
        if connected { Tone::Ok } else { Tone::Neutral },
    )
    .size(9.)
    .id(SharedString::from(format!("connection-dot-{kind}")))
    .label(if connected {
        strings.connections.state_on
    } else {
        strings.connections.state_off
    });

    let trigger = gpui_base::Button::new(ElementId::Name(format!("connection-row-{kind}").into()))
        .accessibility_label(words.title)
        .aria_expanded(unfolded)
        .flex()
        .w_full()
        .items_center()
        .gap_3()
        .px_5()
        .py(u(10.))
        .line_height(relative(1.5))
        .cursor_pointer()
        .hover(|style| style.bg(colors.raised))
        .on_click(move |_, _, cx| {
            open.update(cx, |open, cx| {
                *open = !*open;
                cx.notify();
            });
        })
        .child(ServiceLogo::new(Some(descriptor.logo), words.title, LOGO))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_control()
                        .text_color(colors.ink)
                        .child(words.title),
                )
                .child(
                    div()
                        .mt(u(2.))
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(dot)
                        .child(div().min_w_0().truncate().child(state)),
                ),
        )
        .child(
            svg()
                .path(IconName::ChevronRight.path())
                .size(u(14.))
                .flex_none()
                .text_color(colors.ink_3)
                .when(unfolded, |chevron| {
                    chevron.with_transformation(Transformation::rotate(radians(FRAC_PI_2)))
                }),
        );

    div()
        .debug_selector(move || format!("connection-row-{kind}"))
        .flex()
        .flex_col()
        .child(trigger)
        .when(unfolded, |row| {
            let card = window.use_keyed_state(
                SharedString::from(format!("connection-card-{kind}")),
                cx,
                |window, cx| ConnectionCard::new(descriptor, false, window, cx),
            );

            row.child(div().px_5().pt_1().pb_5().child(card))
        })
        .into_any_element()
}
