use contract::{
    FIELD_NUMBER, FIELD_SECRET, FIELD_TEXT, FIELD_VERSION, FORMAT_IDENTIFIER, FORMAT_PORT, FORMAT_SIZE, Field, Manifest, Resources,
};
use gocompat::json::Value;
use i18n::t;

use super::module::{DEFAULT_APP_ROLE, DEFAULT_PORT, DEFAULT_REMOTE_ROLE, DEFAULT_VERSION};
use crate::query;

pub const ID: &str = "db.postgres";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "database".into(),
        name: "PostgreSQL".into(),
        summary: t!("module.db.postgres.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 1024, disk_mb: 2048 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "version".into(),
                kind: FIELD_VERSION.into(),
                label: t!("module.db.postgres.version.label"),
                options: Some(vec!["18".into(), "17".into(), "16".into()]),
                default: Some(Value::from(DEFAULT_VERSION)),
                ..Field::default()
            },
            Field {
                key: "port".into(),
                kind: FIELD_NUMBER.into(),
                label: t!("module.db.postgres.port.label"),
                help: t!("module.db.postgres.port.help"),
                format: FORMAT_PORT.into(),
                required: true,
                default: Some(Value::from(DEFAULT_PORT)),
                min: 1024,
                max: 65535,
                ..Field::default()
            },
            Field {
                key: "app_role".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.db.postgres.app_role.label"),
                help: t!("module.db.postgres.app_role.help"),
                format: FORMAT_IDENTIFIER.into(),
                required: true,
                default: Some(Value::from(DEFAULT_APP_ROLE)),
                ..Field::default()
            },
            Field {
                key: "remote_role".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.db.postgres.remote_role.label"),
                help: t!("module.db.postgres.remote_role.help"),
                hint_text: t!("module.db.remote.hint"),
                format: FORMAT_IDENTIFIER.into(),
                required: true,
                default: Some(Value::from(DEFAULT_REMOTE_ROLE)),
                ..Field::default()
            },
            Field {
                key: "app_password".into(),
                kind: FIELD_SECRET.into(),
                label: t!("module.db.postgres.app_password.label"),
                required: true,
                generate: true,
                ..Field::default()
            },
            Field {
                key: "remote_password".into(),
                kind: FIELD_SECRET.into(),
                label: t!("module.db.postgres.remote_password.label"),
                help: t!("module.db.postgres.remote_password.help"),
                required: true,
                generate: true,
                ..Field::default()
            },
            Field {
                key: "shared_buffers".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.db.postgres.shared_buffers.label"),
                help: t!("module.db.postgres.shared_buffers.help"),
                hint_text: t!("module.db.postgres.shared_buffers.hint"),
                format: FORMAT_SIZE.into(),
                required: false,
                ..Field::default()
            },
            query::access_field(),
        ],
        runs: true,
        mandatory: false,
        since: "0.1.0".into(),
        ..Manifest::default()
    }
}
