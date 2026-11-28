mod manifest;
mod module;
mod native;

pub use manifest::ID;
pub use module::{Module, PROGRAM};
pub use native::{BIN_PATH, LEGACY_PATH};

#[cfg(test)]
mod tests;
