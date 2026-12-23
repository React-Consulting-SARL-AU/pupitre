//! The demo agent's answers beyond the snapshot and the project commands, one file per area of the app.
//! An area answers the commands it knows and returns `None` for the others; the first answer wins.

mod access;
mod activity;
mod backups;
mod catalog;
mod databases;
mod files;
mod forwards;
mod onboarding;
mod project;
mod services;
mod settings;
mod terminals;
mod transfers;
mod updates;

use serde_json::Value;

use crate::demo::agent::Recording;
use crate::demo::events::Emit;

pub use catalog::{install, link_down, reboot, rebooting, uptime_since_reboot};
pub use project::declared;
pub use services::services as live_services;
pub use updates::agent_version;

/// The agent's own refusal: its code, its sentence, and the `fix` the screen shows as is.
pub struct Refused {
    pub code: &'static str,
    pub message: String,
    pub fix: Option<String>,
}

pub type Answer = Result<Value, Refused>;

/// What one area's demo needs: the server's recording, the folder where its gestures leave their trace,
/// and the request's channel for the events sent before the result.
pub struct Demo<'a> {
    pub server: &'a str,
    pub recording: &'a Recording,
    pub state: &'a std::path::Path,
    pub events: &'a dyn Emit,
}

type Area = fn(&Demo, &str, &Value) -> Option<Answer>;

const AREAS: [Area; 14] = [
    access::answer,
    activity::answer,
    backups::answer,
    catalog::answer,
    databases::answer,
    files::answer,
    forwards::answer,
    onboarding::answer,
    project::answer,
    services::answer,
    settings::answer,
    terminals::answer,
    transfers::answer,
    updates::answer,
];

pub fn answer(demo: &Demo, cmd: &str, params: &Value) -> Option<Answer> {
    AREAS.iter().find_map(|area| area(demo, cmd, params))
}
