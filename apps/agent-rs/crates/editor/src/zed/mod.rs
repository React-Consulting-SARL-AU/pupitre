mod manifest;
mod module;

pub use manifest::ID;
pub use module::{Module, SERVER_DIR};

#[cfg(test)]
mod tests;
