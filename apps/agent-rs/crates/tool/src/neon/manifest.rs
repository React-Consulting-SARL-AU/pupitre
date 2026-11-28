use contract::{CONNECTION_NEON, FIELD_SECRET, Field, Manifest, Resources};
use i18n::t;

pub const ID: &str = "tool.neon";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "tool".into(),
        name: "Neon".into(),
        summary: t!("module.tool.neon.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 0, disk_mb: 128 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![Field {
            key: "api_key".into(),
            kind: FIELD_SECRET.into(),
            label: t!("module.tool.neon.api_key.label"),
            required: true,
            managed: true,
            ..Field::default()
        }],
        connection: CONNECTION_NEON.into(),
        runs: false,
        mandatory: false,
        since: "0.3.0".into(),
    }
}
