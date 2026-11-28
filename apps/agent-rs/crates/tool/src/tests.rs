use std::collections::BTreeMap;
use std::sync::Arc;

use modtest::{Passing, TranscriptOptions};
use modules::Registry;

use crate::{github, onepassword, register_commands, wrangler};

fn registry() -> Registry {
    let mut registry = Registry::new();
    registry.register(Passing::new("core.system"));
    registry.register(github::Module);
    registry.register(onepassword::Module);
    registry.register(wrangler::Module);

    registry
}

#[test]
fn transcripts() {
    modtest::run_transcripts(
        "internal/modules/tool/testdata",
        &TranscriptOptions {
            registry: Arc::new(registry()),
            register: Some(Box::new(|server, engine| register_commands(server, engine.clone()))),
        },
    );
}

#[test]
fn the_manifests_match_the_catalog() {
    let fields = BTreeMap::from([
        (github::ID, vec!["token"]),
        (onepassword::ID, vec!["service_account_token"]),
        (wrangler::ID, vec!["api_token", "account_id"]),
    ]);

    for module in registry().all() {
        let manifest = module.manifest();

        let Some(wanted) = fields.get(manifest.id.as_str()) else {
            continue;
        };

        if let Err(error) = contract::validate_value("Manifest", &manifest) {
            panic!("{}: {error}", manifest.id);
        }

        assert_eq!(manifest.category, "tool", "{} belongs to the tool category", manifest.id);

        let keys: Vec<&str> = manifest.fields.iter().map(|field| field.key.as_str()).collect();
        assert_eq!(&keys, wanted, "{} fields", manifest.id);
    }
}
