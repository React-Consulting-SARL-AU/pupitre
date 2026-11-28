use std::fs::{self, File, OpenOptions, TryLockError};
use std::os::unix::fs::OpenOptionsExt;
use std::thread;
use std::time::{Duration, Instant};

use crate::real::path::dir;
use crate::{Error, Result};

/// The refusal of `hold` once its wait is over, which a caller tells apart with `is_held`.
pub const HELD: &str = "lock held by another process";

const HOLD_POLL: Duration = Duration::from_millis(20);

/// Holds the lock until dropped or released; an empty path held nothing.
#[must_use = "the lock is released as soon as this is dropped"]
pub struct Held(Option<File>);

impl Held {
    pub fn release(self) {}
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(file) = &self.0 {
            let _ = file.unlock();
        }
    }
}

/// Never blocks: a caller shut out, None, has something to tell whoever asked.
pub fn acquire(path: &str) -> Result<Option<Held>> {
    if path.is_empty() {
        return Ok(Some(Held(None)));
    }

    let folder = dir(path);
    fs::create_dir_all(&folder).map_err(|err| Error::io("mkdir", &folder, err))?;

    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
        .map_err(|err| Error::io("open", path, err))?;

    match file.try_lock() {
        Ok(()) => Ok(Some(Held(Some(file)))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(err)) => Err(err.into()),
    }
}

/// A bounded wait, for a read-then-write on a small file whose holder is gone in milliseconds.
pub fn hold(path: &str, wait: Duration) -> Result<Held> {
    let deadline = Instant::now() + wait;

    loop {
        if let Some(held) = acquire(path)? {
            return Ok(held);
        }

        if Instant::now() > deadline {
            return Err(Error::message(HELD));
        }

        thread::sleep(HOLD_POLL);
    }
}

pub fn is_held(err: &Error) -> bool {
    matches!(err, Error::Message(text) if text == HELD)
}

#[cfg(test)]
mod tests;
