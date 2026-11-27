use contract::{BackupDeclaration, BackupLocation, BackupPart};
use gocompat::json::{is_zero, nullable};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

pub const DEFAULT_STATE_PATH: &str = "/var/lib/pupitre/backup.json";
pub const DEFAULT_MARKER_PATH: &str = "/var/lib/pupitre/restore.json";
pub const DEFAULT_STAGING_PATH: &str = "/var/lib/pupitre/restore";

/// What /var/lib/pupitre/backup.json holds: it only ever says what happened, never what may be done.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    #[serde(skip_serializing_if = "is_zero")]
    pub running_since: String,
    /// A dead PID means the process crashed and left `running_since` behind.
    #[serde(skip_serializing_if = "is_zero")]
    pub running_pid: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub last_run_at: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub last_ok_at: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub last_error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<Last>,
    #[serde(rename = "pending_declarations", deserialize_with = "nullable")]
    pub pending: Vec<BackupDeclaration>,
    /// Pruned from the bucket, but the platform still holds their reference.
    #[serde(rename = "pending_forgets", skip_serializing_if = "Vec::is_empty", deserialize_with = "nullable")]
    pub forgotten: Vec<String>,
}

impl Record {
    pub fn read(raw: &[u8]) -> Result<Record, serde_json::Error> {
        gocompat::json::unmarshal(raw)
    }

    pub fn encode(&self) -> Vec<u8> {
        indented(self)
    }

    /// Go's zero time when the last run is not on record.
    pub fn last_run(&self) -> OffsetDateTime {
        gocompat::time::parse_rfc3339(&self.last_run_at).unwrap_or(gocompat::time::ZERO)
    }
}

/// What the next backup copies inside the bucket when a part has not changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Last {
    pub id: String,
    pub key: String,
    pub bytes: i64,
    pub recipient: String,
    pub endpoint: String,
    pub bucket: String,
    /// None is Go's nil slice, written back as the null it read.
    pub parts: Option<Vec<BackupPart>>,
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "nullable")]
    pub warnings: Vec<String>,
}

/// What /var/lib/pupitre/restore.json holds while a restore is under way.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Marker {
    pub id: String,
    pub location: BackupLocation,
    pub revert: bool,
    pub started_at: String,
    /// install.json's digest as the restore left it: another means an install ran since, empty that setup never finished.
    pub installed: String,
    /// Config files held before the restore, copied under the staging folder; None is Go's nil slice, written as null.
    pub before: Option<Vec<String>>,
}

impl Marker {
    pub fn read(raw: &[u8]) -> Result<Marker, serde_json::Error> {
        gocompat::json::unmarshal(raw)
    }

    pub fn encode(&self) -> Vec<u8> {
        indented(self)
    }
}

fn indented(value: &impl Serialize) -> Vec<u8> {
    let mut encoded = gocompat::json::marshal_indent(value, "", "  ");
    encoded.push(b'\n');

    encoded
}

#[cfg(test)]
mod tests;
