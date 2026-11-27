use contract::{FIELD_TEXT, FORMAT_PATH, Field, Manifest, Resources};
use i18n::t;

use crate::mise;

pub const ID: &str = "runtime.go";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "runtime".into(),
        name: "Go".into(),
        summary: t!("module.runtime.go.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 256, disk_mb: 1024 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            mise::GO.field(t!("module.runtime.go.go_versions.label"), t!("module.runtime.go.go_versions.help")),
            Field {
                key: "gopath".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.runtime.go.gopath.label"),
                help: t!("module.runtime.go.gopath.help"),
                format: FORMAT_PATH.into(),
                required: false,
                ..Field::default()
            },
        ],
        runs: false,
        mandatory: false,
        since: "0.3.0".into(),
        ..Manifest::default()
    }
}
