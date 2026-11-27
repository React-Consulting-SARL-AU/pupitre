use std::fmt;

use contract::{ConfigRevision, ConfigState, ErrorCode, Remedy};
use gocompat::json::is_zero;
use i18n::t;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Error {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fix: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remedy: Option<Remedy>,
}

impl Error {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Error {
        Error { code, message: message.into(), fix: String::new(), remedy: None }
    }

    pub fn with_fix(mut self, fix: impl Into<String>) -> Error {
        self.fix = fix.into();

        self
    }

    pub fn with_remedy(mut self, remedy: Remedy) -> Error {
        self.remedy = Some(remedy);

        self
    }

    /// What a Go handler's plain error became: an internal error carrying its text.
    pub fn internal(cause: impl fmt::Display) -> Error {
        Error::new(ErrorCode::Internal, t!("protocol.internal", cause.to_string()))
    }

    pub fn bad_request(message: impl Into<String>) -> Error {
        Error::new(ErrorCode::BadRequest, message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for Error {}

pub(crate) fn secrets_fix() -> String {
    t!("protocol.secrets.fix")
}

pub(crate) fn missing_secrets(cause: String) -> Error {
    Error::bad_request(t!("protocol.secrets.missing", cause)).with_fix(secrets_fix())
}

pub(crate) fn hello_required() -> Error {
    Error::new(ErrorCode::HelloRequired, t!("protocol.hello.required")).with_fix(t!("protocol.hello.required.fix"))
}

pub(crate) fn unknown_command(cmd: &str) -> Error {
    Error::new(ErrorCode::UnknownCommand, t!("protocol.command.unknown", cmd))
}

pub fn license_required() -> Error {
    Error::new(ErrorCode::LicenseRequired, t!("protocol.license.required"))
        .with_fix(t!("protocol.license.required.fix", platform::console("")))
}

/// Never guess at an unreadable configuration: a module handed misread values writes them back misread.
pub fn migration_required(config: ConfigRevision) -> Error {
    match config.state {
        ConfigState::Failed => {
            Error::new(ErrorCode::MigrationRequired, t!("migrate.required.failed")).with_fix(t!("migrate.required.failed.fix"))
        }
        ConfigState::Ahead => Error::new(ErrorCode::MigrationRequired, t!("migrate.required.ahead", config.revision, config.expected))
            .with_fix(t!("migrate.required.ahead.fix")),
        _ => Error::new(ErrorCode::MigrationRequired, t!("migrate.required.pending", config.revision, config.expected))
            .with_fix(t!("migrate.required.pending.fix")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_encodes_without_empty_fields() {
        let error = Error::new(ErrorCode::Busy, "an installation is in progress");

        assert_eq!(gocompat::json::marshal_string(&error), r#"{"code":"busy","message":"an installation is in progress"}"#);
        assert_eq!(error.to_string(), "busy: an installation is in progress");
    }

    #[test]
    fn a_remedy_travels_beside_the_fix() {
        let error = Error::bad_request("port 3000 is already taken by web").with_fix("Use 3001.").with_remedy(Remedy::port_taken(3001));

        assert_eq!(
            gocompat::json::marshal_string(&error),
            r#"{"code":"bad_request","message":"port 3000 is already taken by web","fix":"Use 3001.","remedy":{"code":"port_taken","port_free":3001}}"#
        );
    }

    #[test]
    fn every_migration_state_names_its_own_refusal() {
        i18n::isolated(|| {
            for state in [ConfigState::Pending, ConfigState::Failed, ConfigState::Ahead] {
                let refusal = migration_required(ConfigRevision { revision: 3, expected: 9, state });

                assert_eq!(refusal.code, ErrorCode::MigrationRequired);
                assert!(!refusal.fix.is_empty() && !refusal.message.starts_with("migrate."), "{refusal:?}");
            }
        });
    }
}
