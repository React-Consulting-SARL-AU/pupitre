use contract::{FIELD_SELECT, FIELD_TEXT, Field, Manifest, PATTERN_VERSION_OR_LATEST, Resources};
use gocompat::json::Value;
use i18n::t;

use super::release::LATEST;

pub const ID: &str = "editor.jetbrains";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "editor".into(),
        name: "JetBrains Remote Dev".into(),
        summary: t!("module.editor.jetbrains.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 2048, disk_mb: 6144 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "ide".into(),
                kind: FIELD_SELECT.into(),
                label: t!("module.editor.jetbrains.ide.label"),
                help: t!("module.editor.jetbrains.ide.help"),
                required: true,
                default: Some(Value::from("idea")),
                options: Some(["idea", "webstorm", "pycharm", "phpstorm", "goland"].into_iter().map(String::from).collect()),
                ..Field::default()
            },
            Field {
                key: "version".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.editor.jetbrains.version.label"),
                help: t!("module.editor.jetbrains.version.help"),
                hint_text: t!("module.editor.jetbrains.version.hint"),
                pattern: PATTERN_VERSION_OR_LATEST.into(),
                required: false,
                default: Some(Value::from(LATEST)),
                ..Field::default()
            },
        ],
        runs: true,
        mandatory: false,
        since: "0.1.0".into(),
        ..Manifest::default()
    }
}
