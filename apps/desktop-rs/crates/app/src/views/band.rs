use gpui::{Div, InteractiveElement, MouseButton, Styled, div};
use ui::scale::u;

/// The strip the system draws its window buttons over; pressing it moves the window, twice zooms it.
pub fn window_band() -> Div {
    div()
        .flex()
        .flex_none()
        .h(u(40.))
        .items_center()
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count >= 2 {
                window.titlebar_double_click();
            } else {
                window.start_window_move();
            }
        })
}
