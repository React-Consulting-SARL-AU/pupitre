use contract::{FIELD_NUMBER, FORMAT_PORT, Field, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

pub const ID: &str = "ai.t3code";

pub const DEFAULT_PORT: i64 = 3773;

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "ai".into(),
        name: "T3 Code".into(),
        summary: t!("module.ai.t3code.summary"),
        requires: vec!["core.system".into(), "runtime.node".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 512, disk_mb: 1024 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![Field {
            key: "port".into(),
            kind: FIELD_NUMBER.into(),
            label: t!("module.ai.t3code.port.label"),
            help: t!("module.ai.t3code.port.help"),
            format: FORMAT_PORT.into(),
            required: true,
            default: Some(Value::from(DEFAULT_PORT)),
            min: 1024,
            max: 65535,
            ..Field::default()
        }],
        runs: true,
        mandatory: false,
        since: "3.3.0".into(),
        ..Manifest::default()
    }
}
