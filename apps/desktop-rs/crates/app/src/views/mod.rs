//! One folder per area of the app. A screen agent works inside its own folder; the shared points are
//! `router.rs` (one arm per view, all already there), `scaffold/` and `shell/`.

pub mod access;
pub mod activity;
pub mod backups;
pub mod band;
pub mod catalog;
pub mod config;
pub mod connections;
pub mod dashboard;
pub mod files;
pub mod fleet;
pub mod forwards;
mod gallery;
pub mod help;
pub mod import;
pub mod install;
pub mod onboarding;
pub mod ports;
pub mod project;
pub mod project_add;
pub mod router;
pub mod scaffold;
pub mod servers;
pub mod services;
pub mod settings;
pub mod shell;
pub mod terminals;
pub mod transfers;
pub mod updates;

pub use gallery::Gallery;
