use std::fs::{DirBuilder, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use gocompat::time::rfc3339;

use crate::Clock;

/// A daemon or serve session holds one journal for its whole life; the file keeps everything anyway.
const MEMORY_LINES: usize = 4096;

pub(crate) struct Journal {
    now: Clock,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    file: Option<File>,
    secrets: Vec<String>,
    memory: Vec<String>,
}

impl Journal {
    pub(crate) fn open(path: &str, now: Clock) -> Journal {
        let journal = Journal { now, state: Mutex::default() };
        if path.is_empty() {
            return journal;
        }

        if let Some(folder) = Path::new(path).parent() {
            let _ = DirBuilder::new().recursive(true).mode(0o755).create(folder);
        }

        journal.lock().file = OpenOptions::new().create(true).append(true).mode(0o600).open(path).ok();

        journal
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn hide(&self, secret: &str) {
        let mut state = self.lock();

        if !state.secrets.iter().any(|held| held == secret) {
            state.secrets.push(secret.to_string());
        }
    }

    pub(crate) fn redact(&self, text: &str) -> String {
        redacted(&self.lock().secrets, text)
    }

    pub(crate) fn log(&self, module: &str, text: &str) {
        let text = self.redact(text);
        let line = format!("{} [{module}] {text}", rfc3339((self.now)()));

        let mut state = self.lock();

        if state.memory.len() >= MEMORY_LINES {
            let kept = state.memory.len() - MEMORY_LINES / 2;
            state.memory.drain(..kept);
        }

        state.memory.push(line.clone());

        if let Some(file) = &mut state.file {
            let _ = writeln!(file, "{line}");
        }
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        self.lock().memory.clone()
    }
}

fn redacted(secrets: &[String], text: &str) -> String {
    secrets.iter().fold(text.to_string(), |text, secret| text.replace(secret.as_str(), "[secret]"))
}

#[cfg(test)]
mod tests;
