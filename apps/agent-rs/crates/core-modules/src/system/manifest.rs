use contract::{FIELD_TEXT, FORMAT_EMAIL, FORMAT_PATH, FORMAT_TIMEZONE, Field, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

use super::module::PROJECTS_DIR;

pub const ID: &str = "core.system";

/// Written quoted into .gitconfig, where a control character would end the value and start a new line.
pub const GIT_NAME_PATTERN: &str = r"^[^\x00-\x1f\x7f]+$";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "core".into(),
        name: t!("module.core.system.name"),
        summary: t!("module.core.system.summary"),
        requires: vec![],
        conflicts: vec![],
        resources: Resources { ram_mb: 256, disk_mb: 1024 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "timezone".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.core.system.timezone.label"),
                help: t!("module.core.system.timezone.help"),
                hint_text: t!("module.core.system.timezone.hint"),
                format: FORMAT_TIMEZONE.into(),
                required: true,
                default: Some(Value::from("Etc/UTC")),
                ..Field::default()
            },
            Field {
                key: "git_name".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.core.system.git_name.label"),
                help: t!("module.core.system.git_name.help"),
                pattern: GIT_NAME_PATTERN.into(),
                required: true,
                min_length: 2,
                max_length: 64,
                ..Field::default()
            },
            Field {
                key: "git_email".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.core.system.git_email.label"),
                help: t!("module.core.system.git_email.help"),
                format: FORMAT_EMAIL.into(),
                required: true,
                ..Field::default()
            },
            Field {
                key: "projects_dir".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.core.system.projects_dir.label"),
                help: t!("module.core.system.projects_dir.help"),
                hint_text: t!("module.core.system.projects_dir.hint"),
                format: FORMAT_PATH.into(),
                required: true,
                default: Some(Value::from(PROJECTS_DIR)),
                ..Field::default()
            },
        ],
        runs: false,
        mandatory: true,
        since: "0.1.0".into(),
        ..Manifest::default()
    }
}
