mod backup;
mod manifest;
mod module;

pub use backup::{databases, dump_roles, dump_to, restore_from, restore_roles};
pub use manifest::ID;
pub use module::{DEFAULT_PORT, DEFAULT_VERSION, Module, dump, import, query, shell, url};

#[cfg(test)]
mod backup_tests;
#[cfg(test)]
mod tests;
