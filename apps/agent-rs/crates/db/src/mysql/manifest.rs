use contract::{
    FIELD_NUMBER, FIELD_SECRET, FIELD_SELECT, FIELD_TEXT, FORMAT_IDENTIFIER, FORMAT_PORT, FORMAT_SIZE, Field, Manifest, Resources,
};
use gocompat::json::Value;
use i18n::t;

use super::module::{DEFAULT_APP_ACCOUNT, DEFAULT_PORT, DEFAULT_REMOTE_ACCOUNT, MARIADB_ENGINE, MYSQL_ENGINE};
use crate::query;

pub const ID: &str = "db.mysql";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "database".into(),
        name: t!("module.db.mysql.name"),
        summary: t!("module.db.mysql.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 1024, disk_mb: 2048 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "engine".into(),
                kind: FIELD_SELECT.into(),
                label: t!("module.db.mysql.engine.label"),
                help: t!("module.db.mysql.engine.help"),
                required: true,
                default: Some(Value::from(MYSQL_ENGINE)),
                options: Some(vec![MYSQL_ENGINE.into(), MARIADB_ENGINE.into()]),
                ..Field::default()
            },
            Field {
                key: "port".into(),
                kind: FIELD_NUMBER.into(),
                label: t!("module.db.mysql.port.label"),
                help: t!("module.db.mysql.port.help"),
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
                label: t!("module.db.mysql.app_user.label"),
                help: t!("module.db.mysql.app_user.help"),
                format: FORMAT_IDENTIFIER.into(),
                required: true,
                default: Some(Value::from(DEFAULT_APP_ACCOUNT)),
                ..Field::default()
            },
            Field {
                key: "remote_user".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.db.mysql.remote_user.label"),
                help: t!("module.db.mysql.remote_user.help"),
                hint_text: t!("module.db.remote.hint"),
                format: FORMAT_IDENTIFIER.into(),
                required: true,
                default: Some(Value::from(DEFAULT_REMOTE_ACCOUNT)),
                ..Field::default()
            },
            Field {
                key: "app_password".into(),
                kind: FIELD_SECRET.into(),
                label: t!("module.db.mysql.app_password.label"),
                required: true,
                generate: true,
                ..Field::default()
            },
            Field {
                key: "remote_password".into(),
                kind: FIELD_SECRET.into(),
                label: t!("module.db.mysql.remote_password.label"),
                help: t!("module.db.mysql.remote_password.help"),
                required: true,
                generate: true,
                ..Field::default()
            },
            Field {
                key: "buffer_pool".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.db.mysql.buffer_pool.label"),
                help: t!("module.db.mysql.buffer_pool.help"),
                hint_text: t!("module.db.mysql.buffer_pool.hint"),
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
