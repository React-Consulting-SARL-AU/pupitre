use gpui::{App, Entity, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder, px};
use ui::{ActiveTheme, ButtonVariant, IconButton, IconName, StatusDot, StatusShape, Tone, TypeExt};

use crate::i18n::{fill, t};
use crate::views::forwards::store::{Forwards, PortForward};

/// Electron's `ForwardRow`: the server only when the panel spans several, then where this computer reaches it.
pub fn forward_row(
    forward: &PortForward,
    server_name: Option<&str>,
    forwards: &Entity<Forwards>,
    cx: &App,
) -> impl IntoElement + use<> {
    let words = &t(cx).forwards;
    let colors = cx.theme().colors;
    let port = forward.remote_port.to_string();
    let named = server_name
        .into_iter()
        .chain([forward.label.as_str()])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");

    let address = if forward.local_port == forward.remote_port {
        fill(words.address, &[("port", &forward.local_port.to_string())])
    } else {
        fill(
            words.route,
            &[
                ("local", &forward.local_port.to_string()),
                ("remote", &port),
            ],
        )
    };

    let (shape, tone) = if forward.reconnecting {
        (StatusShape::Breathing, Tone::Warn)
    } else {
        (StatusShape::Filled, Tone::Ok)
    };

    let keep = {
        let forwards = forwards.clone();
        let id = forward.id.clone();
        let kept = forward.kept;

        IconButton::new(
            format!("forward-keep-{}", forward.id),
            IconName::Pin,
            fill(
                if kept { words.unkeep } else { words.keep },
                &[("port", &port)],
            ),
        )
        .variant(ButtonVariant::Discreet)
        .glyph(11.)
        .toggled(kept)
        .on_click(move |_, _, cx| {
            forwards.update(cx, |forwards, cx| forwards.keep(&id, !kept, cx));
        })
    };

    let close = {
        let forwards = forwards.clone();
        let id = forward.id.clone();

        IconButton::new(
            format!("forward-close-{}", forward.id),
            IconName::X,
            fill(words.close, &[("port", &port)]),
        )
        .variant(ButtonVariant::Discreet)
        .glyph(11.)
        .on_click(move |_, _, cx| {
            forwards.update(cx, |forwards, cx| forwards.close(&id, cx));
        })
    };

    let note = |text: String, color| {
        div()
            .pr(px(6.))
            .text_caption()
            .text_color(color)
            .child(text)
    };

    div()
        .flex()
        .gap_2()
        .py(px(6.))
        .pl_3()
        .pr(px(6.))
        .child(
            div()
                .flex_none()
                .h(px(28.))
                .flex()
                .items_center()
                .child(StatusDot::new(shape, tone).size(9.)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_small()
                                .text_color(colors.ink)
                                .child(named),
                        )
                        .child(div().flex().flex_none().child(keep).child(close)),
                )
                .child(
                    div()
                        .pr(px(6.))
                        .truncate()
                        .font_data()
                        .text_caption()
                        .text_color(colors.ink_3)
                        .child(address),
                )
                .when(forward.reconnecting, |column| {
                    column.child(note(words.reconnecting.to_owned(), colors.warn))
                })
                .when_some(forward.moved_from, |column, from| {
                    column.child(note(
                        fill(words.moved, &[("from", &from.to_string())]),
                        colors.ink_3,
                    ))
                }),
        )
}
