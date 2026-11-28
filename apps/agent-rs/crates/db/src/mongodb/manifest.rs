use contract::{FIELD_NUMBER, FIELD_SECRET, FIELD_TEXT, FIELD_VERSION, FORMAT_IDENTIFIER, FORMAT_PORT, Field, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

use super::module::{DEFAULT_APP_USER, DEFAULT_PORT, DEFAULT_VERSION};
use crate::query;

pub const ID: &str = "db.mongodb";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "database".into(),
        name: "MongoDB".into(),
        summary: t!("module.db.mongodb.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 1024, disk_mb: 2048 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "version".into(),
                kind: FIELD_VERSION.into(),
                label: t!("module.db.mongodb.version.label"),
                options: Some(vec!["8.0".into(), "7.0".into()]),
                default: Some(Value::from(DEFAULT_VERSION)),
                ..Field::default()
            },
            Field {
                key: "port".into(),
                kind: FIELD_NUMBER.into(),
                label: t!("module.db.mongodb.port.label"),
                help: t!("module.db.mongodb.port.help"),
                format: FORMAT_PORT.into(),
                required: true,
                default: Some(Value::from(DEFAULT_PORT)),
                min: 1024,
                max: 65535,
                ..Field::default()
            },
            Field {
                key: "app_user".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.db.mongodb.app_user.label"),
                help: t!("module.db.mongodb.app_user.help"),
                format: FORMAT_IDENTIFIER.into(),
                required: true,
                default: Some(Value::from(DEFAULT_APP_USER)),
                ..Field::default()
            },
            Field {
                key: "app_password".into(),
                kind: FIELD_SECRET.into(),
                label: t!("module.db.mongodb.app_password.label"),
                help: t!("module.db.mongodb.app_password.help"),
                required: true,
                generate: true,
                ..Field::default()
            },
            Field {
                key: "cache_mb".into(),
                kind: FIELD_NUMBER.into(),
                label: t!("module.db.mongodb.cache_mb.label"),
                help: t!("module.db.mongodb.cache_mb.help"),
                hint_text: t!("module.db.mongodb.cache_mb.hint"),
                required: false,
                default: Some(Value::from(0)),
                min: 0,
                max: 262144,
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
