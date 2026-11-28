//! A panic inside a GPUI handler cannot unwind and aborts the process: before that, its message, where it struck
//! and the reader's last gesture are written to the app's log and to `crash.log`, under the own folder's `logs`
//! or, for any other run, the system's temporary folder.

use std::io::Write as _;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const CRASH_LOG: &str = "crash.log";

static LAST_GESTURE: Mutex<String> = Mutex::new(String::new());
static LOGS: Mutex<Option<PathBuf>> = Mutex::new(None);

/// A run that touches no folder of its own (`--data`, `--demo`) still leaves its report somewhere it can be read.
pub fn temporary_logs() -> PathBuf {
    std::env::temp_dir().join("pupitre-logs")
}

/// Where the next report goes: the own folder's `logs` once the run is known to be one.
pub fn report_into(logs: PathBuf) {
    if let Ok(mut held) = LOGS.lock() {
        *held = Some(logs);
    }
}

fn logs() -> PathBuf {
    LOGS.lock()
        .ok()
        .and_then(|held| held.clone())
        .unwrap_or_else(temporary_logs)
}

/// A word on what the reader just did, kept for the report should the app abort right after.
pub fn note_gesture(gesture: impl Into<String>) {
    if let Ok(mut held) = LAST_GESTURE.lock() {
        *held = gesture.into();
    }
}

fn last_gesture() -> String {
    LAST_GESTURE
        .lock()
        .map(|held| held.clone())
        .unwrap_or_default()
}

fn message_of(info: &PanicHookInfo<'_>) -> String {
    let payload = info.payload();

    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic with no message".to_owned())
}

/// One report, every fact on its own line.
pub fn crash_report(message: &str, location: &str, gesture: &str, at: &str) -> String {
    format!(
        "Pupitre {} crashed at {at}\nmessage: {message}\nwhere: {location}\nlast gesture: {}\n",
        env!("CARGO_PKG_VERSION"),
        if gesture.is_empty() { "none" } else { gesture }
    )
}

fn write_report(logs: &Path, report: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(logs)?;

    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join(CRASH_LOG))?;

    file.write_all(report.as_bytes())
}

/// Installed first thing in `main`, for every run: the default hook still prints after ours.
pub fn install_crash_report() {
    let previous = std::panic::take_hook();

    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|at| format!("{}:{}", at.file(), at.line()))
            .unwrap_or_default();
        let at = chrono::Utc::now().to_rfc3339();
        let report = crash_report(&message_of(info), &location, &last_gesture(), &at);

        log::error!("{report}");

        if let Err(error) = write_report(&logs(), &report) {
            log::error!("the crash report was not written: {error}");
        }

        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_names_the_message_the_place_and_the_last_gesture_and_is_appended() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let report = crash_report(
            "called `Option::unwrap()` on a `None` value",
            "crates/terminal/src/view.rs:412",
            "scrolled the terminal",
            "2026-11-28T09:00:00Z",
        );

        assert!(report.contains("scrolled the terminal"));
        assert!(report.contains("crates/terminal/src/view.rs:412"));
        assert!(crash_report("m", "w", "", "t").contains("last gesture: none"));

        write_report(folder.path(), &report).unwrap_or_else(|error| panic!("{error}"));
        write_report(folder.path(), &report).unwrap_or_else(|error| panic!("{error}"));

        let written = std::fs::read_to_string(folder.path().join(CRASH_LOG))
            .unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(written.matches("crashed at").count(), 2);
    }
}
