use contract::{FIELD_TEXT, Field, Manifest, PATTERN_VERSION_OR_LATEST, Resources};
use gocompat::json::Value;
use i18n::t;

use super::module::LATEST;

pub const ID: &str = "editor.zed";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "editor".into(),
        name: "Zed Remote Server".into(),
        summary: t!("module.editor.zed.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 256, disk_mb: 256 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![Field {
            key: "version".into(),
            kind: FIELD_TEXT.into(),
            label: t!("module.editor.zed.version.label"),
            help: t!("module.editor.zed.version.help"),
            hint_text: t!("module.editor.zed.version.hint"),
            pattern: PATTERN_VERSION_OR_LATEST.into(),
            required: false,
            default: Some(Value::from(LATEST)),
            ..Field::default()
        }],
        runs: true,
        mandatory: false,
        since: "0.1.0".into(),
        ..Manifest::default()
    }
}
