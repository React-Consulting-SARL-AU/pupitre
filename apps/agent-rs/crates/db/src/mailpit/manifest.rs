use contract::{FIELD_NUMBER, FORMAT_PORT, Field, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

use super::module::{DEFAULT_HTTP_PORT, DEFAULT_SMTP_PORT};

pub const ID: &str = "db.mailpit";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "database".into(),
        name: "Mailpit".into(),
        summary: t!("module.db.mailpit.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 64, disk_mb: 128 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "smtp_port".into(),
                kind: FIELD_NUMBER.into(),
                label: t!("module.db.mailpit.smtp_port.label"),
                help: t!("module.db.mailpit.smtp_port.help"),
                format: FORMAT_PORT.into(),
                required: true,
                default: Some(Value::from(DEFAULT_SMTP_PORT)),
                min: 1024,
                max: 65535,
                ..Field::default()
            },
            Field {
                key: "http_port".into(),
                kind: FIELD_NUMBER.into(),
                label: t!("module.db.mailpit.http_port.label"),
                help: t!("module.db.mailpit.http_port.help"),
                format: FORMAT_PORT.into(),
                required: true,
                default: Some(Value::from(DEFAULT_HTTP_PORT)),
                min: 1024,
                max: 65535,
                ..Field::default()
            },
        ],
        runs: true,
        mandatory: false,
        since: "0.2.0".into(),
        ..Manifest::default()
    }
}
