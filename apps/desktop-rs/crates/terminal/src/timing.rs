//! `RUST_LOG=pupitre::terminal=trace`: each step of a keystroke and of its echo, stamped on one monotonic clock,
//! so a run on a real server shows where the time goes.

use std::sync::OnceLock;
use std::time::Instant;

pub const TARGET: &str = "pupitre::terminal";

static ORIGIN: OnceLock<Instant> = OnceLock::new();

#[derive(Debug, Clone, Copy)]
pub enum Step {
    /// A key or a paste became bytes for the program.
    Key,
    /// Those bytes reached ssh's stdin, as tmux commands.
    Written,
    /// tmux's `%output` for the pane was read off ssh's stdout.
    Read,
    /// The output was handed to the view: at once, or held for the frame batch.
    Delivered,
    Held,
    /// The grid has played it.
    Parsed,
    /// The view painted a frame.
    Painted,
}

pub fn enabled() -> bool {
    log::log_enabled!(target: TARGET, log::Level::Trace)
}

/// Milliseconds since the first stamp of the run.
fn now() -> f64 {
    ORIGIN.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.
}

pub fn mark(step: Step, session: &str, bytes: usize) {
    if enabled() {
        log::trace!(target: TARGET, "{:>10.3}ms {step:?} {session} {bytes}B", now());
    }
}
