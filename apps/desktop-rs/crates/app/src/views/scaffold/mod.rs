//! The page frame every screen is built on. `Section`, `Panel`, `Fact` and the controls come from `ui`.

mod filter;
mod refusal;
mod screen;

pub use filter::filter_field;
pub use refusal::{account_said, refused, said};
pub use screen::Screen;
#[cfg(test)]
pub use screen::{BAND, TITLE_MIN};
