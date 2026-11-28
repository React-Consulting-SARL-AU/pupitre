use gpui::{App, ElementId, Entity, Focusable, SharedString, Window};
use gpui_base::input::{InputEvent, InputState};

/// A text field held by a draft: typing writes through `on_change`, and a value the draft changed itself is shown back.
/// The handler is taken once, so `key` must name the field for as long as it means the same thing.
pub fn bound(
    key: impl Into<ElementId>,
    value: &str,
    placeholder: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    on_change: impl Fn(String, &mut App) + 'static,
) -> Entity<InputState> {
    let first = value.to_owned();
    let placeholder = placeholder.into();

    let state = window.use_keyed_state(key, cx, move |window, cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder);

        state.set_value(first, window, cx);
        cx.subscribe_self(move |state: &mut InputState, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                on_change(state.value().to_string(), cx);
            }
        })
        .detach();

        state
    });

    let typing = state.focus_handle(cx).is_focused(window);

    if !typing && state.read(cx).value().as_ref() != value {
        state.update(cx, |state, cx| {
            state.set_value(value.to_owned(), window, cx)
        });
    }

    state
}

/// The same, for a whole number: what does not read as one is held as -1, shown empty, and refused by every check.
pub fn bound_number(
    key: impl Into<ElementId>,
    value: i64,
    window: &mut Window,
    cx: &mut App,
    on_change: impl Fn(i64, &mut App) + 'static,
) -> Entity<InputState> {
    let shown = if value < 0 {
        String::new()
    } else {
        value.to_string()
    };

    bound(key, &shown, "", window, cx, move |text, cx| {
        on_change(text.trim().parse().unwrap_or(-1), cx);
    })
}
