use contract::{FIELD_BOOLEAN, Field, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

pub const ID: &str = "core.hardening";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "core".into(),
        name: t!("module.core.hardening.name"),
        summary: t!("module.core.hardening.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 64, disk_mb: 64 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![boolean("ssh_443"), boolean("keep_root")],
        runs: false,
        mandatory: true,
        since: "0.1.0".into(),
        ..Manifest::default()
    }
}

fn boolean(key: &str) -> Field {
    Field {
        key: key.into(),
        kind: FIELD_BOOLEAN.into(),
        label: t!(&format!("module.core.hardening.{key}.label")),
        help: t!(&format!("module.core.hardening.{key}.help")),
        hint_text: t!(&format!("module.core.hardening.{key}.hint")),
        required: false,
        default: Some(Value::Bool(false)),
        ..Field::default()
    }
}
