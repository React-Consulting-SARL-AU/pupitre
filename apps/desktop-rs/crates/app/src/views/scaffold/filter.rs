use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
};
use gpui_base::input::InputState;
use ui::TextField;
use ui::scale::u;

const WIDTH: f32 = 264.;

/// The field that narrows a list, and what it says for now: trimmed and lowercase.
pub fn filter_field(
    id: impl Into<ElementId>,
    placeholder: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> (AnyElement, String) {
    let placeholder = placeholder.into();
    let input = window.use_keyed_state(id, cx, move |window, cx| {
        InputState::new(window, cx).placeholder(placeholder)
    });
    let wanted = input.read(cx).value().trim().to_lowercase();

    (
        div()
            .w(u(WIDTH))
            .child(TextField::line(&input))
            .into_any_element(),
        wanted,
    )
}
