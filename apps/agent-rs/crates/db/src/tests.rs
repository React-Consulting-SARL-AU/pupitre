use std::sync::Arc;

use modtest::{Passing, TranscriptOptions};
use modules::Registry;

use crate::{mongodb, mysql, postgres, redis, register_commands};

fn registry() -> Registry {
    let mut registry = Registry::new();
    registry.register(Passing::new("core.system"));
    registry.register(mysql::Module);
    registry.register(postgres::Module);
    registry.register(mongodb::Module);
    registry.register(redis::Module);

    registry
}

#[test]
fn transcripts() {
    modtest::run_transcripts(
        "internal/modules/db/testdata",
        &TranscriptOptions {
            registry: Arc::new(registry()),
            register: Some(Box::new(|server, engine| register_commands(server, engine.clone()))),
        },
    );
}
