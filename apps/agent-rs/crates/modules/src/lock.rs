use contract::ErrorCode;
use i18n::t;
use sys::lock::Held;

use crate::Result;

/// The mutex only knows this process; a serve left behind by a dropped channel is another one, still installing.
pub(crate) fn lock_file(path: &str) -> Result<Held> {
    match sys::lock::acquire(path)? {
        Some(held) => Ok(held),
        None => Err(busy().into()),
    }
}

pub(crate) fn busy() -> protocol::Error {
    protocol::Error::new(ErrorCode::Busy, t!("engine.busy")).with_fix(t!("engine.busy.fix"))
}

#[cfg(test)]
mod tests;
