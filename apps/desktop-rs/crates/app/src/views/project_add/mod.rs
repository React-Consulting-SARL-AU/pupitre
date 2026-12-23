mod attempts;
#[cfg(test)]
mod attempts_tests;
mod folder_create;
pub(crate) mod github;
mod repos;
#[cfg(test)]
mod scripted;
#[cfg(all(test, target_os = "macos"))]
mod shots;
mod source;
pub(crate) mod store;
#[cfg(test)]
mod tests;
mod view;
mod waiting;

use gpui::{AnyElement, App, IntoElement, Window, div};

pub use store::ProjectAdd;

pub fn screen(_: &mut Window, cx: &mut App) -> AnyElement {
    ProjectAdd::get(cx).map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
}
