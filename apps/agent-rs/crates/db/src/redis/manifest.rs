use contract::{FIELD_BOOLEAN, FIELD_NUMBER, FIELD_SECRET, FIELD_SELECT, FORMAT_PORT, Field, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

use super::module::{DEFAULT_POLICY, DEFAULT_PORT, POLICIES};
use crate::query;

pub const ID: &str = "db.redis";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "database".into(),
        name: "Redis".into(),
        summary: t!("module.db.redis.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 128, disk_mb: 256 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "password".into(),
                kind: FIELD_SECRET.into(),
                label: t!("module.db.redis.password.label"),
                required: true,
                generate: true,
                ..Field::default()
            },
            Field {
                key: "port".into(),
                kind: FIELD_NUMBER.into(),
                label: t!("module.db.redis.port.label"),
                help: t!("module.db.redis.port.help"),
                format: FORMAT_PORT.into(),
                required: true,
                default: Some(Value::from(DEFAULT_PORT)),
                min: 1024,
                max: 65535,
                ..Field::default()
            },
            Field {
                key: "persistence".into(),
                kind: FIELD_BOOLEAN.into(),
                label: t!("module.db.redis.persistence.label"),
                help: t!("module.db.redis.persistence.help"),
                required: false,
                default: Some(Value::from(true)),
                ..Field::default()
            },
            Field {
                key: "maxmemory_mb".into(),
                kind: FIELD_NUMBER.into(),
                label: t!("module.db.redis.maxmemory_mb.label"),
                help: t!("module.db.redis.maxmemory_mb.help"),
                required: false,
                default: Some(Value::from(0)),
                min: 0,
                max: 262144,
                ..Field::default()
            },
            Field {
                key: "maxmemory_policy".into(),
                kind: FIELD_SELECT.into(),
                label: t!("module.db.redis.maxmemory_policy.label"),
                help: t!("module.db.redis.maxmemory_policy.help"),
                required: true,
                default: Some(Value::from(DEFAULT_POLICY)),
                options: Some(POLICIES.map(String::from).to_vec()),
                ..Field::default()
            },
            query::access_field(),
        ],
        runs: true,
        mandatory: false,
        since: "0.3.0".into(),
        ..Manifest::default()
    }
}
