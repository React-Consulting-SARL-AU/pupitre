//! The configuration forms generated from the manifests' fields, one chosen service at a time.
//! Embedded between the catalogue and the install, by the services screen's add flow and by the onboarding.

pub mod connection_block;
#[cfg(test)]
mod connection_tests;
pub mod draft;
mod field_control;
mod index;
mod list_field;
pub mod module_config;
mod module_group;
pub mod problem;
pub mod screen;
mod secret_field;
mod versions_field;
