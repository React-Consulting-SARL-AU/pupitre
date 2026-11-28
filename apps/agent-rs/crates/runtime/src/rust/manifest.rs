use contract::{Manifest, Resources};
use i18n::t;

use crate::mise;

pub const ID: &str = "runtime.rust";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "runtime".into(),
        name: "Rust".into(),
        summary: t!("module.runtime.rust.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 512, disk_mb: 2048 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![mise::RUST.field(t!("module.runtime.rust.rust_versions.label"), t!("module.runtime.rust.rust_versions.help"))],
        runs: false,
        mandatory: false,
        since: "0.2.0".into(),
        ..Manifest::default()
    }
}
