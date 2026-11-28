use modules::{Error, Result};

/// errors.Join: the second error, when there is one, on its own line.
pub(crate) fn joined(first: Error, second: Result<()>) -> Error {
    match second {
        Ok(()) => first,
        Err(other) => format!("{first}\n{other}").into(),
    }
}
