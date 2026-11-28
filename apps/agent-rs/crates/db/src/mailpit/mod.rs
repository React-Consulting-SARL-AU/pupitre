mod manifest;
mod module;

pub use manifest::ID;
pub use module::{BIN_PATH, DEFAULT_HTTP_PORT, DEFAULT_SMTP_PORT, Module, PROGRAM, UNIT};

#[cfg(test)]
mod tests;
