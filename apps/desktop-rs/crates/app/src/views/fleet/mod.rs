mod grant;
mod panel;
pub mod store;
#[cfg(test)]
mod tests;

use gpui::{AnyElement, App, IntoElement, Window};

pub use grant::{grant_detail, grant_open};
pub use store::{Fleet, Removal};

/// Under the servers' list: the organizations, then what the grants say that the rows cannot.
/// `silent_when_empty` in the onboarding, where "nothing granted" would stand in the way of adding a machine.
pub fn panel(silent_when_empty: bool, window: &mut Window, cx: &mut App) -> AnyElement {
    let key = if silent_when_empty {
        "fleet-panel-silent"
    } else {
        "fleet-panel"
    };

    window
        .use_keyed_state(key, cx, move |_, cx| {
            panel::FleetPanel::new(silent_when_empty, cx)
        })
        .into_any_element()
}
