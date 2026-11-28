use contract::{CONNECTION_SUPABASE, FIELD_SECRET, Field, Manifest, Resources};
use i18n::t;

pub const ID: &str = "tool.supabase";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "tool".into(),
        name: "Supabase".into(),
        summary: t!("module.tool.supabase.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 0, disk_mb: 128 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![Field {
            key: "access_token".into(),
            kind: FIELD_SECRET.into(),
            label: t!("module.tool.supabase.access_token.label"),
            required: true,
            managed: true,
            ..Field::default()
        }],
        connection: CONNECTION_SUPABASE.into(),
        runs: false,
        mandatory: false,
        since: "0.2.0".into(),
    }
}
