use contract::{CONNECTION_GITHUB, FIELD_SECRET, Field, Manifest, Resources};
use i18n::t;

pub const ID: &str = "tool.github";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "tool".into(),
        name: "GitHub".into(),
        summary: t!("module.tool.github.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 64, disk_mb: 128 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![Field {
            key: "token".into(),
            kind: FIELD_SECRET.into(),
            label: t!("module.tool.github.token.label"),
            required: true,
            managed: true,
            ..Field::default()
        }],
        connection: CONNECTION_GITHUB.into(),
        runs: false,
        mandatory: false,
        since: "0.1.0".into(),
    }
}
