use contract::{FIELD_BOOLEAN, Field, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

use crate::mise;

pub const ID: &str = "runtime.node";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "runtime".into(),
        name: "Node.js".into(),
        summary: t!("module.runtime.node.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 256, disk_mb: 1536 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            mise::NODE.field(t!("module.runtime.node.node_versions.label"), t!("module.runtime.node.node_versions.help")),
            boolean("bun", true),
            boolean("pnpm", true),
            boolean("yarn", false),
        ],
        runs: false,
        mandatory: false,
        since: "0.1.0".into(),
        ..Manifest::default()
    }
}

fn boolean(key: &str, default: bool) -> Field {
    Field {
        key: key.into(),
        kind: FIELD_BOOLEAN.into(),
        label: t!(&format!("module.runtime.node.{key}.label")),
        help: t!(&format!("module.runtime.node.{key}.help")),
        required: false,
        default: Some(Value::Bool(default)),
        ..Field::default()
    }
}
