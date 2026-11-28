use contract::{Manifest, Resources};
use i18n::t;

pub const ID: &str = "ai.gemini";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "ai".into(),
        name: "Gemini CLI".into(),
        summary: t!("module.ai.gemini.summary"),
        requires: vec!["core.system".into(), "runtime.node".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 512, disk_mb: 512 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![],
        runs: true,
        mandatory: false,
        since: "0.2.0".into(),
        ..Manifest::default()
    }
}
