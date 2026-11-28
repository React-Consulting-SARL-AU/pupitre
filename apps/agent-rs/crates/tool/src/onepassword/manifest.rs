use contract::{CONNECTION_ONE_PASSWORD, FIELD_SECRET, Field, Manifest, Resources};
use i18n::t;

pub const ID: &str = "tool.1password";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "tool".into(),
        name: "1Password".into(),
        summary: t!("module.tool.1password.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 64, disk_mb: 128 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![Field {
            key: "service_account_token".into(),
            kind: FIELD_SECRET.into(),
            label: t!("module.tool.1password.service_account_token.label"),
            required: true,
            managed: true,
            ..Field::default()
        }],
        connection: CONNECTION_ONE_PASSWORD.into(),
        runs: false,
        mandatory: false,
        since: "0.1.0".into(),
    }
}
