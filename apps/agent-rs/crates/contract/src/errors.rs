use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    HelloRequired,
    ProtocolMismatch,
    BadRequest,
    InvalidConfig,
    UnknownCommand,
    LicenseRequired,
    ProjectNotFound,
    ModuleNotFound,
    NoReport,
    ServiceNotFound,
    BadSignature,
    DowngradeRefused,
    MigrationRequired,
    Busy,
    StorageRefused,
    BackupMissing,
    BackupUnsupported,
    BackupCorrupt,
    PrivilegeRequired,
    AccessRefused,
    Internal,
}

pub const ERROR_CODES: [ErrorCode; 21] = [
    ErrorCode::HelloRequired,
    ErrorCode::ProtocolMismatch,
    ErrorCode::BadRequest,
    ErrorCode::InvalidConfig,
    ErrorCode::UnknownCommand,
    ErrorCode::LicenseRequired,
    ErrorCode::ProjectNotFound,
    ErrorCode::ModuleNotFound,
    ErrorCode::NoReport,
    ErrorCode::ServiceNotFound,
    ErrorCode::BadSignature,
    ErrorCode::DowngradeRefused,
    ErrorCode::MigrationRequired,
    ErrorCode::Busy,
    ErrorCode::StorageRefused,
    ErrorCode::BackupMissing,
    ErrorCode::BackupUnsupported,
    ErrorCode::BackupCorrupt,
    ErrorCode::PrivilegeRequired,
    ErrorCode::AccessRefused,
    ErrorCode::Internal,
];

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::HelloRequired => "hello_required",
            ErrorCode::ProtocolMismatch => "protocol_mismatch",
            ErrorCode::BadRequest => "bad_request",
            ErrorCode::InvalidConfig => "invalid_config",
            ErrorCode::UnknownCommand => "unknown_command",
            ErrorCode::LicenseRequired => "license_required",
            ErrorCode::ProjectNotFound => "project_not_found",
            ErrorCode::ModuleNotFound => "module_not_found",
            ErrorCode::NoReport => "no_report",
            ErrorCode::ServiceNotFound => "service_not_found",
            ErrorCode::BadSignature => "bad_signature",
            ErrorCode::DowngradeRefused => "downgrade_refused",
            ErrorCode::MigrationRequired => "migration_required",
            ErrorCode::Busy => "busy",
            ErrorCode::StorageRefused => "storage_refused",
            ErrorCode::BackupMissing => "backup_missing",
            ErrorCode::BackupUnsupported => "backup_unsupported",
            ErrorCode::BackupCorrupt => "backup_corrupt",
            ErrorCode::PrivilegeRequired => "privilege_required",
            ErrorCode::AccessRefused => "access_refused",
            ErrorCode::Internal => "internal",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum License {
    Valid,
    Grace,
    Restricted,
    Dev,
}

pub const LICENSES: [License; 4] = [License::Valid, License::Grace, License::Restricted, License::Dev];

impl License {
    pub fn as_str(self) -> &'static str {
        match self {
            License::Valid => "valid",
            License::Grace => "grace",
            License::Restricted => "restricted",
            License::Dev => "dev",
        }
    }

    pub fn parse(text: &str) -> Option<License> {
        LICENSES.into_iter().find(|license| license.as_str() == text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enumeration;

    #[test]
    fn error_codes_match_the_schema() {
        let codes: Vec<String> = ERROR_CODES.iter().map(|code| code.as_str().to_string()).collect();

        assert_eq!(codes, enumeration("ErrorCode"));

        for code in ERROR_CODES {
            assert_eq!(gocompat::json::marshal_string(&code), format!("\"{}\"", code.as_str()));
        }
    }

    #[test]
    fn licenses_match_the_schema() {
        let mut licenses: Vec<String> = LICENSES.iter().map(|license| license.as_str().to_string()).collect();
        let mut declared: Vec<String> =
            serde_json::from_value(crate::definition("HelloResult").unwrap()["properties"]["license"]["enum"].clone()).unwrap();

        licenses.sort();
        declared.sort();

        assert_eq!(licenses, declared);
    }

    #[test]
    fn the_schema_declares_the_contract() {
        for name in [
            "Request",
            "Event",
            "LogEvent",
            "StepEvent",
            "Response",
            "ProtocolError",
            "ErrorCode",
            "RestrictedCommands",
            "HelloParams",
            "HelloResult",
            "PingResult",
            "ProbeResult",
            "CatalogResult",
            "InstallParams",
            "InstallSecrets",
            "InstallResult",
            "SnapshotResult",
            "StatusResult",
            "ProjectUpParams",
            "ProjectAddParams",
            "AgentOpenParams",
            "ServiceSecretParams",
            "DbDumpParams",
            "AgentUpgradeParams",
            "DoctorResult",
            "DiagResult",
            "FileEvent",
            "FsListParams",
            "FsListResult",
            "FsStatParams",
            "FsStatResult",
            "FsReadParams",
            "FsReadResult",
            "FsWriteParams",
            "FsWriteResult",
            "FsMkdirParams",
            "FsMkdirResult",
            "FsRenameParams",
            "FsRenameResult",
            "FsRemoveParams",
            "FsRemoveResult",
            "Manifest",
            "Field",
            "Preset",
            "Presets",
        ] {
            assert!(crate::definition(name).is_some(), "missing definition {name}");
        }
    }
}
