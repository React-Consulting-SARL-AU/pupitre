mod create;
pub mod held;
pub mod keys;
#[cfg(all(test, target_os = "macos"))]
mod screenshots;
pub mod store;
mod usage;

use gpui::{AnyElement, App, IntoElement, ParentElement, Window};

use crate::i18n::t;
use crate::stores::servers::Servers;
use crate::views::access::keys::keys;
use crate::views::access::store::Access;
use crate::views::access::usage::usage;
use crate::views::scaffold::Screen;

pub fn screen(window: &mut Window, cx: &mut App) -> AnyElement {
    let store = Access::get(cx);
    let words = &t(cx).access;
    let eyebrow = Servers::get(cx)
        .read(cx)
        .server()
        .map(|server| server.name.clone())
        .unwrap_or_default();

    Screen::new("access", words.title)
        .eyebrow(eyebrow)
        .child(keys(&store, None, words.keys_title, window, cx))
        .child(usage(cx))
        .into_any_element()
}
