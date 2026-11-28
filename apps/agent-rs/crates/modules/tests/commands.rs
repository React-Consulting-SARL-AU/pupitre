use std::sync::Arc;

use modtest::{Failing, Passing, TranscriptOptions, run_transcripts};
use modules::Registry;

#[test]
fn the_go_transcripts_replay() {
    let mut registry = Registry::new();
    registry.register(Passing::new("core.system"));
    registry.register(Failing {
        id: "db.broken".into(),
        requires: vec!["core.system".into()],
        fail_at: "install-package".into(),
        message: "E: Unable to locate package db-broken".into(),
        ..Failing::default()
    });
    registry.register(Passing {
        requires: vec!["core.system".into()],
        unit: "demo".into(),
        env_key: "DEMO_PASSWORD".into(),
        port: 8080,
        ..Passing::new("tool.demo")
    });
    registry.register(Passing { conflicts: vec!["tool.demo".into()], ..Passing::new("tool.rival") });

    run_transcripts("internal/modules/testdata", &TranscriptOptions { registry: Arc::new(registry), register: None });
}
