use gpui::{App, Entity, IntoElement, ParentElement, Styled, div};
use ui::scale::u;
use ui::{ActiveTheme, ButtonVariant, IconButton, IconName, StatusDot, StatusShape, Tone, TypeExt};

use crate::i18n::{fill, t};
use crate::views::forwards::store::{Forwards, PortForward};

/// Electron's `ProjectAddressForward`: the `ssh -L` that brings this address's port to this computer.
pub fn address_forward(
    forward: &PortForward,
    forwards: &Entity<Forwards>,
    cx: &App,
) -> impl IntoElement + use<> {
    let words = &t(cx).forwards;
    let colors = cx.theme().colors;
    let port = forward.remote_port.to_string();
    let kept = forward.kept;

    let (shape, tone) = if forward.reconnecting {
        (StatusShape::Breathing, Tone::Warn)
    } else {
        (StatusShape::Filled, Tone::Ok)
    };

    let reached = if forward.reconnecting {
        format!("127.0.0.1:{} · {}", forward.local_port, words.reconnecting)
    } else {
        format!("127.0.0.1:{}", forward.local_port)
    };

    let keep = {
        let forwards = forwards.clone();
        let id = forward.id.clone();

        IconButton::new(
            format!("address-forward-keep-{}", forward.id),
            IconName::Pin,
            fill(
                if kept { words.unkeep } else { words.keep },
                &[("port", &port)],
            ),
        )
        .variant(ButtonVariant::Discreet)
        .toggled(kept)
        .on_click(move |_, _, cx| {
            forwards.update(cx, |forwards, cx| forwards.keep(&id, !kept, cx));
        })
    };

    let close = {
        let forwards = forwards.clone();
        let id = forward.id.clone();

        IconButton::new(
            format!("address-forward-close-{}", forward.id),
            IconName::X,
            fill(words.close, &[("port", &port)]),
        )
        .variant(ButtonVariant::Discreet)
        .on_click(move |_, _, cx| {
            forwards.update(cx, |forwards, cx| forwards.close(&id, cx));
        })
    };

    div()
        .flex()
        .items_center()
        .gap_2()
        .pl(u(88.))
        .child(StatusDot::new(shape, tone).size(8.))
        .child(
            div()
                .text_caption()
                .text_color(colors.ink_3)
                .child(words.here),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_data()
                .text_small()
                .text_color(colors.ink_2)
                .child(reached),
        )
        .child(keep)
        .child(close)
}
