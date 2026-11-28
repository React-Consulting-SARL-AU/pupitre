mod manifest;
mod module;

pub use manifest::ID;
pub use module::{BIN_PATH, Module, PROGRAM};

#[cfg(test)]
mod tests;
