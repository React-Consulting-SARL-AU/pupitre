use contract::{FIELD_BOOLEAN, Field, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

use crate::mise;

pub const ID: &str = "runtime.ruby";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "runtime".into(),
        name: "Ruby".into(),
        summary: t!("module.runtime.ruby.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 512, disk_mb: 1536 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            mise::RUBY.field(t!("module.runtime.ruby.ruby_versions.label"), t!("module.runtime.ruby.ruby_versions.help")),
            Field {
                key: "bundler".into(),
                kind: FIELD_BOOLEAN.into(),
                label: t!("module.runtime.ruby.bundler.label"),
                help: t!("module.runtime.ruby.bundler.help"),
                required: false,
                default: Some(Value::Bool(true)),
                ..Field::default()
            },
        ],
        runs: false,
        mandatory: false,
        since: "0.3.0".into(),
        ..Manifest::default()
    }
}
