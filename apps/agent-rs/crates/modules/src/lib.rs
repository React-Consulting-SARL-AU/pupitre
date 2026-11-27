use std::sync::Arc;

use time::OffsetDateTime;

mod commands;
mod context;
pub mod download;
mod engine;
mod journal;
mod lock;
mod module;
mod preflight;
mod registry;
mod resolve;
mod validate;

pub use commands::{emitter, quiet, refusal, register_commands};
pub use context::{Context, ContextOptions};
pub use engine::{
    Config, DEFAULT_INSTALL_PATH, DEFAULT_LOCK_PATH, DEFAULT_LOG_PATH, DEFAULT_REPORT_PATH, Engine, LicenseSource, Request, Secrets, Sink,
    remembered,
};
pub use module::{Account, Error, Module, Outcome, Preflighter, Result, Status, StepError, not_installed, replay};
pub use preflight::{directory_occupied, port_taken, problems, timezone_unknown};
pub use registry::Registry;

/// Read at every step's start and end and every journal line, so a test clock moves on each reading.
pub type Clock = Arc<dyn Fn() -> OffsetDateTime + Send + Sync>;
