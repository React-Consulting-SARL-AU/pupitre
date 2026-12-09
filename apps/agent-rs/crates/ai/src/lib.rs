use contract::ServiceState;
use modules::{Registry, Status};
use sys::Output;

pub mod agents;
pub mod browser;
pub mod claude;
pub mod codex;
pub mod copilot;
pub mod cursor;
pub mod gemini;
pub mod hermes;
pub mod openclaw;
pub mod opencode;
pub mod providers;
pub mod t3code;

mod commands;
mod gateway;
mod npm;
mod path;

/// Go's blank imports of each ai package: the daemon registers the catalogue through these.
pub fn register(registry: &mut Registry) {
    registry.register(browser::Module::default());
    registry.register(claude::Module);
    registry.register(codex::Module);
    registry.register(copilot::Module);
    registry.register(cursor::Module);
    registry.register(gemini::Module);
    registry.register(hermes::Module);
    registry.register(openclaw::Module);
    registry.register(opencode::Module);
    registry.register(t3code::Module);
}

pub use commands::register_commands;

/// A CLI runs when called: installed reads as running, absent as unknown.
fn running(mut status: Status) -> Status {
    status.state = if status.installed { ServiceState::Running } else { ServiceState::Unknown };

    status
}

/// A CLI's own check prints its answer even when it exits non-zero; the flag says whether it exited 0.
fn answered(result: sys::Result<Output>) -> (Output, bool) {
    match result {
        Ok(out) => (out, true),
        Err(error) => (error.output().cloned().unwrap_or_default(), false),
    }
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
