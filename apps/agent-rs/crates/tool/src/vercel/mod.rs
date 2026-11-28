mod manifest;
mod module;

pub use manifest::ID;
pub use module::{Module, PROGRAM};

#[cfg(test)]
mod tests;
