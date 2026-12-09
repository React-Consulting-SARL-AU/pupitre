use std::collections::BTreeMap;
use std::sync::Arc;

use modtest::{Passing, TranscriptOptions};
use modules::Registry;

use crate::{browser, claude, codex, hermes, t3code};

/// The transcript is amd64's on every machine that runs it.
fn registry() -> Registry {
    let mut registry = Registry::new();
    registry.register(Passing::new("core.system"));
    registry.register(Passing::new("runtime.node"));
    registry.register(Passing::new("runtime.python"));
    registry.register(claude::Module);
    registry.register(codex::Module);
    registry.register(hermes::Module);
    registry.register(t3code::Module);
    registry.register(browser::Module { arch: "amd64", ..browser::Module::default() });

    registry
}

#[test]
fn transcripts() {
    modtest::run_transcripts("internal/modules/ai/testdata", &TranscriptOptions { registry: Arc::new(registry()), register: None });
}

#[test]
fn the_four_manifests_match_the_catalog() {
    let fields: BTreeMap<&str, Vec<&str>> = BTreeMap::from([
        (claude::ID, vec![]),
        (codex::ID, vec![]),
        (hermes::ID, vec!["providers", "always_on"]),
        (t3code::ID, vec!["port"]),
        (browser::ID, vec![]),
    ]);

    for module in registry().all() {
        let manifest = module.manifest();

        let Some(wanted) = fields.get(manifest.id.as_str()) else {
            continue;
        };

        contract::validate_value("Manifest", &manifest).unwrap_or_else(|error| panic!("{}: {error}", manifest.id));
        assert_eq!(manifest.category, "ai", "{} belongs to the ai category", manifest.id);

        let keys: Vec<&str> = manifest.fields.iter().map(|field| field.key.as_str()).collect();
        assert_eq!(&keys, wanted, "{} fields", manifest.id);
    }
}

/// Hermes's Configure writes the providers and drives its service: only a gesture of the owner replays it.
#[test]
fn the_daemon_refreshes_what_only_lays_shipped_files() {
    let want = BTreeMap::from([(claude::ID, true), (codex::ID, true), (browser::ID, true), (hermes::ID, false)]);

    for module in registry().all() {
        let id = module.manifest().id;

        if let Some(wanted) = want.get(id.as_str()) {
            assert_eq!(module.refreshed_on_start(), *wanted, "{id} refreshed on start");
        }
    }
}

#[test]
fn the_whole_lot_registers() {
    let mut registry = Registry::new();

    crate::register(&mut registry);

    let ids: Vec<String> = registry.all().iter().map(|module| module.manifest().id).collect();
    for id in [
        browser::ID,
        claude::ID,
        codex::ID,
        crate::copilot::ID,
        crate::cursor::ID,
        crate::gemini::ID,
        hermes::ID,
        crate::openclaw::ID,
        crate::opencode::ID,
        t3code::ID,
    ] {
        assert!(ids.iter().any(|registered| registered == id), "{id} is not registered: {ids:?}");
    }
}
