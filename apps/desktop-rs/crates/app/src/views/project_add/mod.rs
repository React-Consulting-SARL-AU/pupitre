mod folder_create;
pub(crate) mod github;
mod repos;
mod source;
pub(crate) mod store;
#[cfg(test)]
mod tests;
mod view;

use gpui::{AnyElement, App, IntoElement, Window, div};

pub use store::ProjectAdd;

pub fn screen(_: &mut Window, cx: &mut App) -> AnyElement {
    ProjectAdd::get(cx).map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
}
