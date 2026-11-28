mod manifest;
mod module;

pub use manifest::ID;
pub use module::{BINARY_PATH, LINK_PATH, Module};

#[cfg(test)]
mod tests;
