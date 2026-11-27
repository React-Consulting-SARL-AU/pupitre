use std::fmt;

use contract::ErrorCode;
use i18n::t;

/// What Go's Runner returns as an error: a refusal worded for the app, or the machine failing under it.
#[derive(Debug)]
pub enum Error {
    Refused(protocol::Error),
    Sys(sys::Error),
}

impl Error {
    /// A plain failure reaches the app as an internal error carrying its text, as Go's dispatch turns it.
    pub fn into_protocol(self) -> protocol::Error {
        match self {
            Error::Refused(refusal) => refusal,
            Error::Sys(failure) => protocol::Error::internal(failure),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Refused(refusal) => refusal.fmt(f),
            Error::Sys(failure) => failure.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<sys::Error> for Error {
    fn from(failure: sys::Error) -> Error {
        Error::Sys(failure)
    }
}

impl From<protocol::Error> for Error {
    fn from(refusal: protocol::Error) -> Error {
        Error::Refused(refusal)
    }
}

pub(crate) fn unknown_backup(name: &str) -> Error {
    protocol::Error::new(ErrorCode::BadRequest, t!("migrate.backup.unknown", name)).with_fix(t!("migrate.backup.unknown.fix")).into()
}

pub(crate) fn unreadable_ledger(path: &str, cause: &str) -> Error {
    protocol::Error::new(ErrorCode::MigrationRequired, t!("migrate.ledger.unreadable", path, cause))
        .with_fix(t!("migrate.ledger.unreadable.fix", path))
        .into()
}

pub(crate) fn busy() -> Error {
    protocol::Error::new(ErrorCode::Busy, t!("migrate.busy")).with_fix(t!("migrate.busy.fix")).into()
}
