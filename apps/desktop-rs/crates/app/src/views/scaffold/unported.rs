use gpui::{AnyElement, App, IntoElement};

use crate::i18n::t;
use crate::stores::navigation::View;
use crate::stores::servers::Servers;
use crate::views::scaffold::Screen;
use crate::views::shell::view_title;

/// The frame of a view whose screen is not ported yet: the place exists, so navigation and history work.
pub fn unported(view: View, cx: &App) -> AnyElement {
    let eyebrow = Servers::get(cx)
        .read(cx)
        .server()
        .map(|server| server.name.clone())
        .unwrap_or_default();

    Screen::new(view.slug(), view_title(view, t(cx)))
        .eyebrow(eyebrow)
        .into_any_element()
}
