use std::sync::Arc;

use modtest::TranscriptOptions;
use modules::Registry;

use crate::{Options, register_commands};

/// The catalogue has no part in a probe: an empty registry answers the same lines as Go's modules.Default().
#[test]
fn transcripts() {
    modtest::run_transcripts(
        "internal/probe/testdata",
        &TranscriptOptions {
            registry: Arc::new(Registry::new()),
            register: Some(Box::new(|server, engine| {
                register_commands(
                    server,
                    Options {
                        sys: engine.sys.clone(),
                        root: String::new(),
                        projects_dir: String::new(),
                        version: engine.agent_version.clone(),
                    },
                );
            })),
        },
    );
}
