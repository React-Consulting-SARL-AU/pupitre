use contract::{CONNECTION_INFISICAL, FIELD_SECRET, FIELD_TEXT, FORMAT_URL, Field, INFISICAL, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

pub const ID: &str = "tool.infisical";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "tool".into(),
        name: "Infisical".into(),
        summary: t!("module.tool.infisical.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 0, disk_mb: 128 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "domain".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.tool.infisical.domain.label"),
                format: FORMAT_URL.into(),
                required: true,
                default: Some(Value::from(INFISICAL.default_domain.clone())),
                managed: true,
                ..Field::default()
            },
            Field {
                key: "client_id".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.tool.infisical.client_id.label"),
                pattern: INFISICAL.client_id_pattern.clone(),
                max_length: INFISICAL.client_id_max,
                required: true,
                managed: true,
                ..Field::default()
            },
            Field {
                key: "client_secret".into(),
                kind: FIELD_SECRET.into(),
                label: t!("module.tool.infisical.client_secret.label"),
                required: true,
                managed: true,
                ..Field::default()
            },
        ],
        connection: CONNECTION_INFISICAL.into(),
        runs: false,
        mandatory: false,
        since: "2.4.0".into(),
    }
}
