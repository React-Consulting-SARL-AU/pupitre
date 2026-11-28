use std::sync::Arc;

use modules::{Engine, Registry};
use protocol::Server;

pub mod backup;
pub mod hardening;
pub mod system;

/// Go's blank imports of each core package: the daemon registers the catalogue through these.
pub fn register(registry: &mut Registry) {
    registry.register(backup::Module);
    registry.register(hardening::Module);
    registry.register(system::Module);
}

pub fn register_commands(server: &mut Server, engine: Arc<Engine>) {
    hardening::register_commands(server, engine);
}

#[cfg(test)]
mod tests;
