use contract::{Manifest, Resources};
use i18n::t;

use crate::mise;

pub const ID: &str = "runtime.java";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "runtime".into(),
        name: "Java (Temurin)".into(),
        summary: t!("module.runtime.java.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 1024, disk_mb: 1024 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![mise::JAVA.field(t!("module.runtime.java.java_versions.label"), t!("module.runtime.java.java_versions.help"))],
        runs: false,
        mandatory: false,
        since: "0.1.0".into(),
        ..Manifest::default()
    }
}
