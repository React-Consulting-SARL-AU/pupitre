use contract::{FIELD_BOOLEAN, FIELD_LIST, Field, ITEMS_SECRET, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

use crate::providers;

pub const ID: &str = "ai.hermes";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "ai".into(),
        name: "Hermes Agent".into(),
        summary: t!("module.ai.hermes.summary"),
        requires: vec!["core.system".into(), "runtime.python".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 512, disk_mb: 1024 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "providers".into(),
                kind: FIELD_LIST.into(),
                label: t!("module.ai.hermes.providers.label"),
                help: t!("module.ai.hermes.providers.help"),
                hint_text: t!("module.ai.hermes.providers.hint"),
                required: true,
                items: ITEMS_SECRET.into(),
                min: 1,
                max: 8,
                pattern: providers::SHAPE.into(),
                ..Field::default()
            },
            Field {
                key: "always_on".into(),
                kind: FIELD_BOOLEAN.into(),
                label: t!("module.ai.hermes.always_on.label"),
                help: t!("module.ai.hermes.always_on.help"),
                required: false,
                default: Some(Value::Bool(false)),
                ..Field::default()
            },
        ],
        runs: true,
        mandatory: false,
        since: "0.1.0".into(),
        ..Manifest::default()
    }
}
