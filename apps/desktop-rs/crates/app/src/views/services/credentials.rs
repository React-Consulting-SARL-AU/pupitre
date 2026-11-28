use gpui::{AnyElement, App, ElementId, Entity, IntoElement, ParentElement, Styled, div};
use ui::{ActiveTheme, Button, ButtonSize, ButtonVariant, IconName, Panel, Section, TypeExt};

use crate::i18n::t;
use crate::views::services::store::{CONNECTION_LABEL, ServicesStore};

const MASK: &str = "••••••••••••";

fn row(label: &str, store: &Entity<ServicesStore>, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.services;
    let colors = cx.theme().colors;
    let held = store.read(cx);
    let shown = held.revealed(label).map(str::to_owned);
    let asking = held.is_asking(label);
    let copied = held.copied(label);
    let id = |gesture: &str| ElementId::Name(format!("credential-{gesture}-{label}").into());
    let name = if label == CONNECTION_LABEL {
        words.credentials_connection_label.to_owned()
    } else {
        label.to_owned()
    };

    let toggle = {
        let store = store.clone();
        let label = label.to_owned();

        if shown.is_some() {
            Button::new(id("hide"), strings.common.hide)
                .icon(IconName::Lock)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Discreet)
                .on_click(move |_, _, cx| store.update(cx, |store, cx| store.hide(&label, cx)))
        } else {
            Button::new(id("reveal"), words.credential_reveal)
                .icon(IconName::Eye)
                .size(ButtonSize::Sm)
                .loading(asking)
                .on_click(move |_, _, cx| {
                    store.update(cx, |store, cx| store.reveal(&label, false, cx));
                })
        }
    };

    let copy = {
        let store = store.clone();
        let label = label.to_owned();

        Button::new(
            id("copy"),
            if copied {
                strings.common.copied
            } else {
                words.credential_copy
            },
        )
        .icon(if copied {
            IconName::Check
        } else {
            IconName::Copy
        })
        .size(ButtonSize::Sm)
        .loading(asking)
        .on_click(move |_, _, cx| store.update(cx, |store, cx| store.reveal(&label, true, cx)))
    };

    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_control()
                        .text_color(colors.ink)
                        .child(name),
                )
                .child(
                    div()
                        .mt_1()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(shown.unwrap_or_else(|| MASK.to_owned())),
                ),
        )
        .child(toggle)
        .child(copy)
        .into_any_element()
}

/// Electron's `ServiceCredentials`: labels only; a value is read again each time it is shown or copied.
pub fn credentials(
    labels: &[String],
    database: bool,
    store: &Entity<ServicesStore>,
    cx: &App,
) -> Option<AnyElement> {
    if labels.is_empty() && !database {
        return None;
    }

    let words = &t(cx).services;
    let mut section = Section::new(words.credentials_title);

    if database {
        let asker = store.clone();

        section = section.action(
            Button::new("credentials-url", words.credentials_connection_url)
                .icon(IconName::ExternalLink)
                .size(ButtonSize::Sm)
                .loading(store.read(cx).is_asking(CONNECTION_LABEL))
                .on_click(move |_, _, cx| {
                    asker.update(cx, |store, cx| store.reveal(CONNECTION_LABEL, false, cx));
                }),
        );
    }

    if !labels.is_empty() {
        section = section.child(
            Panel::new()
                .list()
                .children(labels.iter().map(|label| row(label, store, cx))),
        );
    }

    Some(section.into_any_element())
}
