mod caddyfile;
mod manifest;
mod module;
mod proxy;

pub use manifest::ID;
pub use module::{Module, PROVIDER};
pub use proxy::{restart, status, sync};

#[cfg(test)]
mod tests;
