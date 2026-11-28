use contract::{FIELD_BOOLEAN, FIELD_LIST, Field, ITEMS_TEXT, Manifest, PATTERN_EXTENSION_ID, Resources};
use gocompat::json::Value;
use i18n::t;

pub const ID: &str = "editor.vscode";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "editor".into(),
        name: "VS Code Remote SSH".into(),
        // Cursor and Windsurf lay their server the same way, so this module prepares the machine for all three.
        summary: t!("module.editor.vscode.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 512, disk_mb: 1024 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "extensions".into(),
                kind: FIELD_LIST.into(),
                label: t!("module.editor.vscode.extensions.label"),
                help: t!("module.editor.vscode.extensions.help"),
                hint_text: t!("module.editor.vscode.extensions.hint"),
                pattern: PATTERN_EXTENSION_ID.into(),
                required: false,
                items: ITEMS_TEXT.into(),
                max: 32,
                ..Field::default()
            },
            Field {
                key: "tunnel".into(),
                kind: FIELD_BOOLEAN.into(),
                label: t!("module.editor.vscode.tunnel.label"),
                help: t!("module.editor.vscode.tunnel.help"),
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
