//! An install, configure, upgrade or replay run: each module's live steps, the journal, the verdict.
//! Embedded after the configuration, by the services screen's add flow and by the onboarding.

pub mod duration;
pub mod flow;
pub mod journal;
pub mod managed;
pub mod module_row;
pub mod progress;
mod report;
pub mod screen;
#[cfg(all(test, target_os = "macos"))]
mod screenshots;
pub mod status;
pub mod step_label;
pub mod step_row;
pub mod store;
