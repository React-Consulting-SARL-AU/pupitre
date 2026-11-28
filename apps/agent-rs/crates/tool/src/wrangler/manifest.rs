use contract::{CONNECTION_WRANGLER, FIELD_SECRET, FIELD_TEXT, Field, Manifest, Resources};
use i18n::t;

pub const ID: &str = "tool.wrangler";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "tool".into(),
        name: "Wrangler".into(),
        summary: t!("module.tool.wrangler.summary"),
        requires: vec!["core.system".into(), "runtime.node".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 256, disk_mb: 256 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "api_token".into(),
                kind: FIELD_SECRET.into(),
                label: t!("module.tool.wrangler.api_token.label"),
                required: true,
                managed: true,
                ..Field::default()
            },
            Field {
                key: "account_id".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.tool.wrangler.account_id.label"),
                required: true,
                managed: true,
                ..Field::default()
            },
        ],
        connection: CONNECTION_WRANGLER.into(),
        runs: false,
        mandatory: false,
        since: "0.2.0".into(),
    }
}
