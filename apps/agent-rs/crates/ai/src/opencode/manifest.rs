use contract::{Manifest, Resources};
use i18n::t;

pub const ID: &str = "ai.opencode";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "ai".into(),
        name: "OpenCode".into(),
        summary: t!("module.ai.opencode.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 512, disk_mb: 256 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![],
        runs: true,
        mandatory: false,
        since: "0.2.0".into(),
        ..Manifest::default()
    }
}
