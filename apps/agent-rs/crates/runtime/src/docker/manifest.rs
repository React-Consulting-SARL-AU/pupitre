use contract::{FIELD_BOOLEAN, FIELD_TEXT, FORMAT_PATH, FORMAT_SIZE, Field, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

pub const ID: &str = "runtime.docker";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "runtime".into(),
        name: "Docker".into(),
        summary: t!("module.runtime.docker.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 512, disk_mb: 4096 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "compose".into(),
                kind: FIELD_BOOLEAN.into(),
                label: t!("module.runtime.docker.compose.label"),
                help: t!("module.runtime.docker.compose.help"),
                required: false,
                default: Some(Value::Bool(true)),
                ..Field::default()
            },
            Field {
                key: "data_root".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.runtime.docker.data_root.label"),
                help: t!("module.runtime.docker.data_root.help"),
                hint_text: t!("module.runtime.docker.data_root.hint"),
                format: FORMAT_PATH.into(),
                required: false,
                ..Field::default()
            },
            Field {
                key: "log_max_size".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.runtime.docker.log_max_size.label"),
                help: t!("module.runtime.docker.log_max_size.help"),
                format: FORMAT_SIZE.into(),
                required: false,
                ..Field::default()
            },
        ],
        runs: true,
        mandatory: false,
        since: "0.3.0".into(),
        ..Manifest::default()
    }
}
