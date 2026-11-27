use contract::{
    BACKUP, CONNECTION_BACKUP, FIELD_BOOLEAN, FIELD_LIST, FIELD_NUMBER, FIELD_SECRET, FIELD_TEXT, FORMAT_URL, Field, ITEMS_TEXT, Manifest,
    Resources,
};
use gocompat::json::Value;
use i18n::t;

pub const ID: &str = "core.backup";

pub const DEFAULT_REGION: &str = "auto";
pub const DEFAULT_PREFIX: &str = "pupitre";
pub const DEFAULT_INTERVAL: i64 = 24;
pub const DEFAULT_HOUR: i64 = 3;
pub const DEFAULT_KEEP: i64 = 14;
pub const MAX_INTERVAL: i64 = 720;
pub const MAX_KEEP: i64 = 365;
pub(super) const LAST_HOUR: i64 = 23;
const MAX_EXTRA_PATHS: i64 = 32;

const PREFIX_PATTERN: &str = "^[A-Za-z0-9._-]+(/[A-Za-z0-9._-]+)*$";
const RECIPIENT_PATTERN: &str = "^[A-Za-z0-9+/]{43}=$";
const SALT_PATTERN: &str = "^[A-Za-z0-9+/]{22}==$";
/// A number field without Min accepts a negative; this pattern is what keeps it at zero or above.
const NATURAL_PATTERN: &str = "^[0-9]+$";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "core".into(),
        name: t!("module.core.backup.name"),
        summary: t!("module.core.backup.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 64, disk_mb: 0 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                format: FORMAT_URL.into(),
                pattern: BACKUP.endpoint_pattern.clone(),
                required: true,
                managed: true,
                ..text("endpoint")
            },
            Field {
                pattern: BACKUP.region_pattern.clone(),
                required: true,
                default: Some(Value::from(DEFAULT_REGION)),
                max_length: 64,
                managed: true,
                ..text("region")
            },
            Field {
                pattern: BACKUP.bucket_pattern.clone(),
                required: true,
                min_length: 3,
                max_length: 63,
                managed: true,
                ..text("bucket")
            },
            Field {
                pattern: PREFIX_PATTERN.into(),
                required: true,
                default: Some(Value::from(DEFAULT_PREFIX)),
                max_length: 200,
                managed: true,
                ..text("prefix")
            },
            Field { required: false, default: Some(Value::Bool(true)), managed: true, ..labelled("path_style", FIELD_BOOLEAN) },
            Field { required: true, managed: true, ..text("access_key_id") },
            Field { required: true, managed: true, ..labelled("secret_access_key", FIELD_SECRET) },
            Field { pattern: RECIPIENT_PATTERN.into(), required: true, managed: true, ..text("recipient") },
            Field { pattern: SALT_PATTERN.into(), required: true, managed: true, ..text("kdf_salt") },
            Field {
                pattern: NATURAL_PATTERN.into(),
                required: true,
                default: Some(Value::from(DEFAULT_INTERVAL)),
                max: MAX_INTERVAL,
                ..helped("interval_hours", FIELD_NUMBER)
            },
            Field {
                pattern: NATURAL_PATTERN.into(),
                required: true,
                default: Some(Value::from(DEFAULT_HOUR)),
                max: LAST_HOUR,
                ..helped("hour", FIELD_NUMBER)
            },
            Field { required: true, default: Some(Value::from(DEFAULT_KEEP)), min: 1, max: MAX_KEEP, ..helped("keep", FIELD_NUMBER) },
            Field { required: false, default: Some(Value::Bool(true)), ..labelled("databases", FIELD_BOOLEAN) },
            Field { required: false, default: Some(Value::Bool(true)), ..helped("home", FIELD_BOOLEAN) },
            Field { required: false, default: Some(Value::Bool(true)), ..labelled("projects", FIELD_BOOLEAN) },
            Field { required: false, default: Some(Value::Bool(false)), ..helped("projects_env_only", FIELD_BOOLEAN) },
            Field {
                required: false,
                items: ITEMS_TEXT.into(),
                pattern: BACKUP.extra_path_pattern.clone(),
                max: MAX_EXTRA_PATHS,
                ..helped("extra_paths", FIELD_LIST)
            },
            Field {
                required: false,
                items: ITEMS_TEXT.into(),
                pattern: BACKUP.project_item.clone(),
                ..helped("exclude_projects", FIELD_LIST)
            },
            Field {
                required: false,
                items: ITEMS_TEXT.into(),
                pattern: BACKUP.database_item.clone(),
                ..helped("exclude_databases", FIELD_LIST)
            },
        ],
        connection: CONNECTION_BACKUP.into(),
        runs: false,
        mandatory: false,
        since: "0.8.0".into(),
    }
}

fn text(key: &str) -> Field {
    labelled(key, FIELD_TEXT)
}

fn labelled(key: &str, kind: &str) -> Field {
    Field { key: key.into(), kind: kind.into(), label: t!(&format!("module.core.backup.{key}.label")), ..Field::default() }
}

fn helped(key: &str, kind: &str) -> Field {
    Field { help: t!(&format!("module.core.backup.{key}.help")), ..labelled(key, kind) }
}
