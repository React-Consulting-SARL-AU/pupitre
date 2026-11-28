mod manifest;
mod module;

pub use manifest::ID;
pub use module::{Module, PROGRAM, UNIT};

#[cfg(test)]
mod tests;
