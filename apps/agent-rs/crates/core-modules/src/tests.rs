use std::sync::Arc;

use modtest::TranscriptOptions;
use modules::Registry;

#[test]
fn transcripts() {
    let mut registry = Registry::new();
    crate::register(&mut registry);

    modtest::run_transcripts(
        "internal/modules/core/testdata",
        &TranscriptOptions {
            registry: Arc::new(registry),
            register: Some(Box::new(|server, engine| crate::register_commands(server, engine.clone()))),
        },
    );
}
