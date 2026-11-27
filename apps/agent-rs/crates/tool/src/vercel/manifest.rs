use contract::{CONNECTION_VERCEL, FIELD_SECRET, Field, Manifest, Resources};
use i18n::t;

pub const ID: &str = "tool.vercel";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "tool".into(),
        name: "Vercel".into(),
        summary: t!("module.tool.vercel.summary"),
        requires: vec!["core.system".into(), "runtime.node".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 256, disk_mb: 256 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![Field {
            key: "token".into(),
            kind: FIELD_SECRET.into(),
            label: t!("module.tool.vercel.token.label"),
            required: true,
            managed: true,
            ..Field::default()
        }],
        connection: CONNECTION_VERCEL.into(),
        runs: false,
        mandatory: false,
        since: "0.2.0".into(),
    }
}
