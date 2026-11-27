mod machine;
mod manifest;
mod module;
mod templates;
mod unit;
mod user;

pub use manifest::{GIT_NAME_PATTERN, ID};
pub use module::{HOME, Module, PACKAGES, PROJECTS_DIR, SHELL, USER};
pub use unit::{RESUME_UNIT, RESUME_UNIT_FILE, RESUME_UNIT_PATH, UNIT, UNIT_FILE, UNIT_PATH};

#[cfg(test)]
mod tests;
