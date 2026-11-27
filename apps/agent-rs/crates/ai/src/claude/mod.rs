mod manifest;
mod module;
mod native;

pub use manifest::ID;
pub use module::{Module, PROGRAM, target};
pub use native::BIN_PATH;

#[cfg(test)]
mod tests;
