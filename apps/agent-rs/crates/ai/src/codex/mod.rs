mod manifest;
mod module;

pub use manifest::ID;
pub use module::{Module, PROGRAM, target};

#[cfg(test)]
mod tests;
