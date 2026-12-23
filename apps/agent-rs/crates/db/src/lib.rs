use modules::Registry;

mod commands;
mod databases;
pub mod dumps;
mod held;
mod joined;
pub mod mailpit;
pub mod mongodb;
pub mod mysql;
pub mod postgres;
pub mod query;
pub mod redis;
pub mod room;
pub mod stream;

pub use commands::register_commands;

/// Go's blank imports of each database package: the daemon registers the catalogue through these.
pub fn register(registry: &mut Registry) {
    registry.register(mailpit::Module);
    registry.register(mongodb::Module);
    registry.register(mysql::Module);
    registry.register(postgres::Module);
    registry.register(redis::Module);
}

#[cfg(test)]
mod tests;
