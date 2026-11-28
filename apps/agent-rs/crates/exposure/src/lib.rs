use modules::Registry;

pub mod caddy;
pub mod cloudflare;
mod cloudflared;
mod commands;
mod gateway;
pub mod routes;
pub mod tailscale;

pub use commands::{register_commands, resync, settle};

/// Go's blank imports of each exposure package: the daemon registers the catalogue through these.
pub fn register(registry: &mut Registry) {
    registry.register(caddy::Module);
    registry.register(cloudflare::Module);
    registry.register(tailscale::Module);
}

#[cfg(test)]
mod tests;
