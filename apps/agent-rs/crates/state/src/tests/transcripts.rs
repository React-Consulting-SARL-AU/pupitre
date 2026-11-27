use std::sync::Arc;

use modtest::{Passing, TranscriptOptions};
use modules::Registry;
use time::Duration;

use super::*;

/// Real agent modules, plus demo modules with and without a unit, so driving and refusing a service both show.
fn agent_registry() -> Registry {
    let mut registry = Registry::new();
    registry.register(ai::claude::Module);
    registry.register(ai::codex::Module);
    registry.register(ai::hermes::Module);
    registry.register(runtime::node::Module);
    registry.register(runtime::python::Module);
    registry.register(Passing::new("core.system"));
    registry.register(Passing { requires: vec!["core.system".into()], unit: "demo".into(), port: 8080, ..Passing::new("tool.demo") });

    registry
}

#[test]
fn transcripts() {
    modtest::run_transcripts(
        "internal/state/testdata",
        &TranscriptOptions {
            registry: Arc::new(agent_registry()),
            register: Some(Box::new(|server, engine| {
                let reader = Reader::from_engine(
                    engine,
                    Options {
                        follow: FollowOptions { limit: Duration::nanoseconds(-1), sleep: Some(quick()), ..FollowOptions::default() },
                        self_pid: Some(Arc::new(|| 900)),
                        sleep: Some(quick()),
                        ..Options::default()
                    },
                );

                register_commands(server, Arc::new(reader));
            })),
        },
    );
}
