use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, div};
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, CopyField, IconButton,
    IconName, Section, TypeExt,
};

use crate::i18n::{fill, t};
use crate::views::forwards::store::{Forwards, PortForward};
use crate::views::services::store::ServicesStore;

fn open_forward(forward: &PortForward, forwards: &Entity<Forwards>, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.services;
    let port = forward.remote_port.to_string();
    let help = match forward.moved_from {
        Some(from) => fill(
            words.forward_moved,
            &[("from", &from.to_string()), ("port", &port)],
        ),
        None => fill(words.forward_help, &[("port", &port)]),
    };
    let closer = forwards.clone();
    let id = forward.id.clone();

    div()
        .flex()
        .items_end()
        .gap_2()
        .child(
            div().min_w_0().flex_1().child(
                CopyField::new(
                    format!("service-forward-{}", forward.id),
                    words.forward_address,
                    format!("127.0.0.1:{}", forward.local_port),
                    fill(strings.common.copy, &[("label", words.forward_address)]),
                    strings.common.copied,
                )
                .help(help),
            ),
        )
        .child(
            div().pb_6().child(
                IconButton::new(
                    format!("service-forward-close-{}", forward.id),
                    IconName::X,
                    words.forward_close,
                )
                .variant(ButtonVariant::Danger)
                .on_click(move |_, _, cx| {
                    closer.update(cx, |forwards, cx| forwards.close(&id, cx));
                }),
            ),
        )
        .into_any_element()
}

/// Electron's `ServiceForward`: an `ssh -L` of the app, the service staying on the server's loopback.
pub fn forward(
    port: Option<u16>,
    server: &str,
    store: &Entity<ServicesStore>,
    cx: &mut App,
) -> Option<AnyElement> {
    let port = port?;
    let forwards = Forwards::get(cx);
    let strings = t(cx);
    let words = &strings.services;
    let colors = cx.theme().colors;
    let open: Vec<PortForward> = forwards
        .read(cx)
        .list()
        .into_iter()
        .filter(|forward| forward.server_id == server && forward.remote_port == port)
        .collect();
    let opener = store.clone();

    let refusal = store.read(cx).forward_refused().map(|refused| {
        let (message, fix) = refused.said(strings);
        let dismisser = store.clone();

        Callout::new(CalloutTone::Danger, message).fix(fix).action(
            IconButton::new(
                "service-forward-refused-hide",
                IconName::X,
                strings.common.hide,
            )
            .variant(ButtonVariant::Discreet)
            .glyph(12.)
            .on_click(move |_, _, cx| {
                dismisser.update(cx, |store, cx| store.dismiss_forward(cx));
            }),
        )
    });

    let body = if open.is_empty() {
        div()
            .text_small()
            .text_color(colors.ink_3)
            .child(words.forward_empty)
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(
                open.iter()
                    .map(|forward| open_forward(forward, &forwards, cx)),
            )
            .into_any_element()
    };

    Some(
        Section::new(words.forward_title)
            .action(
                Button::new(
                    "service-forward-open",
                    fill(words.forward_open, &[("port", &port.to_string())]),
                )
                .icon(IconName::Cable)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| {
                    opener.update(cx, |store, cx| store.forward(port, cx));
                }),
            )
            .children(refusal)
            .child(body)
            .into_any_element(),
    )
}
