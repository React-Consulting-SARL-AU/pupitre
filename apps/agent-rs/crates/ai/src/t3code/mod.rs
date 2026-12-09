mod manifest;
mod module;
mod pair;

pub use manifest::{DEFAULT_PORT, ID};
pub use module::{Module, PROGRAM, UNIT};
pub use pair::{PairResult, pair};

#[cfg(test)]
mod tests;
