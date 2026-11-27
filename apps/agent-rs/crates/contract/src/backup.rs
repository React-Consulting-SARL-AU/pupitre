use std::sync::LazyLock;

use gocompat::json::{is_zero, nullable};
use serde::{Deserialize, Serialize};

use crate::const_of;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct BackupConstants {
    pub format: i64,
    pub container: BackupContainer,
    pub kdf: BackupKdfConstants,
    pub id_pattern: String,
    pub extra_path_pattern: String,
    #[serde(rename = "database_item_pattern")]
    pub database_item: String,
    #[serde(rename = "project_item_pattern")]
    pub project_item: String,
    pub endpoint_pattern: String,
    pub bucket_pattern: String,
    pub region_pattern: String,
    pub name_pattern: String,
    pub name_max: i64,
    pub excluded_dirs: Vec<String>,
    pub home_paths: Vec<String>,
    pub home_excluded: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupContainer {
    pub magic: String,
    pub header_bytes: usize,
    pub chunk_bytes: usize,
    pub min_chunk_bytes: usize,
    pub max_chunk_bytes: usize,
    pub tag_bytes: usize,
    pub info: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupKdfConstants {
    pub alg: String,
    pub iterations: u32,
    pub salt_bytes: usize,
    pub key_bytes: usize,
}

pub static BACKUP: LazyLock<BackupConstants> = LazyLock::new(|| const_of("Backup"));

pub const BACKUP_TRIGGER_SCHEDULE: &str = "schedule";
pub const BACKUP_TRIGGER_MANUAL: &str = "manual";

pub const BACKUP_PART_SETUP: &str = "setup";
pub const BACKUP_PART_HOME: &str = "home";
pub const BACKUP_PART_DATABASE: &str = "database";
pub const BACKUP_PART_PROJECT: &str = "project";
pub const BACKUP_PART_PATH: &str = "path";

pub const BACKUP_PROJECTS_FULL: &str = "full";
pub const BACKUP_PROJECTS_ENV: &str = "env";
pub const BACKUP_PROJECTS_NONE: &str = "none";

pub const BACKUP_DUMP_PG_CUSTOM: &str = "pg_custom";
pub const BACKUP_DUMP_PG_ROLES: &str = "pg_roles";
pub const BACKUP_DUMP_SQL: &str = "sql";
pub const BACKUP_DUMP_MYSQL_USERS: &str = "mysql_users";
pub const BACKUP_DUMP_MONGO_ARCHIVE: &str = "mongo_archive";
pub const BACKUP_DUMP_RDB: &str = "rdb";

/// A database part of the whole engine: the Postgres roles, the Redis snapshot.
pub const BACKUP_WHOLE_SERVER: &str = "*";

pub const BACKUP_MANIFEST_KEY: &str = "manifest.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupGitState {
    pub repo: String,
    pub branch: String,
    pub dirty: i64,
    pub ahead: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupPart {
    pub kind: String,
    pub key: String,
    pub bytes: i64,
    pub sha256: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub fingerprint: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub engine: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub name: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub format: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git: Option<BackupGitState>,
    #[serde(skip_serializing_if = "is_zero")]
    pub path: String,
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "nullable")]
    pub paths: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupServer {
    pub id: String,
    pub hostname: String,
    pub arch: String,
    pub agent_version: String,
    pub config_revision: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupKdf {
    pub alg: String,
    pub iterations: i64,
    pub salt: String,
}

/// Go never leaves these lists nil: a run fills them through orEmpty, and a manifest read back passes the schema first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupManifest {
    pub format: i64,
    pub id: String,
    pub created_at: String,
    pub trigger: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub name: String,
    pub server: BackupServer,
    pub recipient: String,
    pub kdf: BackupKdf,
    #[serde(deserialize_with = "nullable")]
    pub modules: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub running: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub parts: Vec<BackupPart>,
    #[serde(deserialize_with = "nullable")]
    pub warnings: Vec<String>,
    /// None in a backup made before the settings could leave anything out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded: Option<BackupExcluded>,
}

/// Items as the settings name them: a project's name, or `engine:name` and `redis:*` for a database.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupExcluded {
    #[serde(deserialize_with = "nullable")]
    pub projects: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub databases: Vec<String>,
}

pub fn database_item(engine: &str, name: &str) -> String {
    format!("{engine}:{name}")
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupContentProject {
    pub name: String,
    pub repo: bool,
    pub included: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupContentDatabase {
    pub engine: String,
    pub name: String,
    pub item: String,
    pub included: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupContentsResult {
    #[serde(deserialize_with = "nullable")]
    pub projects: Vec<BackupContentProject>,
    #[serde(deserialize_with = "nullable")]
    pub databases: Vec<BackupContentDatabase>,
    #[serde(deserialize_with = "nullable")]
    pub unreadable: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupLocation {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub key: String,
    pub path_style: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupCounts {
    pub setup: bool,
    pub home: bool,
    pub databases: i64,
    pub projects: i64,
    pub paths: i64,
}

/// What the platform keeps of a backup: where it lies and how to open it, never its contents.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupDeclaration {
    pub id: String,
    pub created_at: String,
    pub trigger: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub name: String,
    pub bytes: i64,
    pub counts: BackupCounts,
    pub config_revision: i64,
    pub agent_version: String,
    pub recipient: String,
    pub kdf_salt: String,
    pub location: BackupLocation,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupBeat {
    pub interval_hours: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub last_run_at: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub last_ok_at: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub last_error: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub last_warnings: i64,
}

/// The private key travels only for a restore.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupSecrets {
    pub access_key_id: String,
    pub secret_access_key: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub private_key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupLastRun {
    pub at: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub id: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub bytes: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub error: String,
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "nullable")]
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupStatusResult {
    pub configured: bool,
    pub interval_hours: i64,
    pub keep: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub next_run_at: String,
    pub running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<BackupLastRun>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupRunResult {
    pub id: String,
    pub key: String,
    pub bytes: i64,
    #[serde(deserialize_with = "nullable")]
    pub parts: Vec<BackupPart>,
    #[serde(deserialize_with = "nullable")]
    pub warnings: Vec<String>,
    pub declared: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupDeleteResult {
    pub deleted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupRestoreSetupResult {
    pub id: String,
    #[serde(deserialize_with = "nullable")]
    pub modules: Vec<String>,
    #[serde(rename = "defer", deserialize_with = "nullable")]
    pub deferred: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub extra: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub projects: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub dropped: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub parts: Vec<BackupPart>,
    #[serde(deserialize_with = "nullable")]
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupRestoreDataResult {
    #[serde(deserialize_with = "nullable")]
    pub restored: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub failed: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub started: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub warnings: Vec<String>,
}

/// The platform keeps counts only, never a name.
pub fn counts_of(parts: &[BackupPart]) -> BackupCounts {
    let mut counts = BackupCounts::default();

    for part in parts {
        match part.kind.as_str() {
            BACKUP_PART_SETUP => counts.setup = true,
            BACKUP_PART_HOME => counts.home = true,
            BACKUP_PART_DATABASE => counts.databases += 1,
            BACKUP_PART_PROJECT => counts.projects += 1,
            BACKUP_PART_PATH => counts.paths += 1,
            _ => {}
        }
    }

    counts
}

#[cfg(test)]
mod tests;
