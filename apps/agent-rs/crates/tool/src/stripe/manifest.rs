use contract::{CONNECTION_STRIPE, FIELD_SECRET, Field, Manifest, Resources};
use i18n::t;

pub const ID: &str = "tool.stripe";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "tool".into(),
        name: "Stripe".into(),
        summary: t!("module.tool.stripe.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 0, disk_mb: 64 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![Field {
            key: "api_key".into(),
            kind: FIELD_SECRET.into(),
            label: t!("module.tool.stripe.api_key.label"),
            required: true,
            managed: true,
            ..Field::default()
        }],
        connection: CONNECTION_STRIPE.into(),
        runs: false,
        mandatory: false,
        since: "0.2.0".into(),
    }
}
