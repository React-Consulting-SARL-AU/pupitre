use gpui::{App, IntoElement, ParentElement};
use ui::{Fact, FactList, Inset, Panel, Section};

use crate::i18n::t;

pub fn usage(cx: &App) -> impl IntoElement {
    let words = &t(cx).access;

    Section::new(words.usage_title).child(
        Panel::new().inset(Inset::Lg).child(
            FactList::new()
                .columns(3)
                .child(Fact::new(words.usage_browser, words.usage_browser_detail).prose())
                .child(Fact::new(words.usage_client, words.usage_client_detail).prose())
                .child(Fact::new(words.usage_socket, words.usage_socket_detail).prose()),
        ),
    )
}
