use gpui::{AnyElement, App, Window};

use crate::stores::navigation::View;
use crate::views::scaffold::unported;

pub fn screen(_: &mut Window, cx: &mut App) -> AnyElement {
    unported(View::Help, cx)
}
