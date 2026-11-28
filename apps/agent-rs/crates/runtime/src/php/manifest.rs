use contract::{FIELD_BOOLEAN, FIELD_TEXT, FORMAT_SIZE, Field, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

use crate::mise;

pub const ID: &str = "runtime.php";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "runtime".into(),
        name: "PHP".into(),
        summary: t!("module.runtime.php.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 512, disk_mb: 2048 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            mise::PHP.field(t!("module.runtime.php.php_versions.label"), t!("module.runtime.php.php_versions.help")),
            Field {
                key: "composer".into(),
                kind: FIELD_BOOLEAN.into(),
                label: t!("module.runtime.php.composer.label"),
                help: t!("module.runtime.php.composer.help"),
                required: false,
                default: Some(Value::Bool(true)),
                ..Field::default()
            },
            Field {
                key: "memory_limit".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.runtime.php.memory_limit.label"),
                help: t!("module.runtime.php.memory_limit.help"),
                hint_text: t!("module.runtime.php.memory_limit.hint"),
                format: FORMAT_SIZE.into(),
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
