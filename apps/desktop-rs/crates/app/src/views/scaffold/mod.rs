//! The page frame every screen is built on. `Section`, `Panel`, `Fact` and the controls come from `ui`.

mod refusal;
mod screen;
mod unported;

pub use refusal::{account_said, refused, said};
pub use screen::Screen;
#[cfg(test)]
pub use screen::{BAND, TITLE_MIN};
pub use unported::unported;
