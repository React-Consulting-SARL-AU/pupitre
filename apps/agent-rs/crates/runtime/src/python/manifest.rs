use contract::{Manifest, Resources};
use i18n::t;

use crate::mise;

pub const ID: &str = "runtime.python";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "runtime".into(),
        name: "Python (uv)".into(),
        summary: t!("module.runtime.python.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 256, disk_mb: 1024 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            mise::PYTHON.field(t!("module.runtime.python.python_versions.label"), t!("module.runtime.python.python_versions.help")),
        ],
        runs: false,
        mandatory: false,
        since: "0.1.0".into(),
        ..Manifest::default()
    }
}
