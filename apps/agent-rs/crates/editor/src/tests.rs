use std::collections::BTreeMap;
use std::sync::Arc;

use modtest::{Passing, TranscriptOptions};
use modules::Registry;

use crate::{jetbrains, vscode, zed};

fn registry() -> Registry {
    let mut registry = Registry::new();
    registry.register(Passing::new("core.system"));
    registry.register(jetbrains::Module);
    registry.register(vscode::Module);
    registry.register(zed::Module);

    registry
}

#[test]
fn transcripts() {
    modtest::run_transcripts("internal/modules/editor/testdata", &TranscriptOptions { registry: Arc::new(registry()), register: None });
}

#[test]
fn the_three_manifests_match_the_catalog() {
    let fields =
        BTreeMap::from([(jetbrains::ID, vec!["ide", "version"]), (vscode::ID, vec!["extensions", "tunnel"]), (zed::ID, vec!["version"])]);

    for module in registry().all() {
        let manifest = module.manifest();

        let Some(wanted) = fields.get(manifest.id.as_str()) else {
            continue;
        };

        contract::validate_value("Manifest", &manifest).unwrap_or_else(|err| panic!("{}: {err}", manifest.id));
        assert_eq!(manifest.category, "editor", "{} belongs to the editor category", manifest.id);

        let keys: Vec<&str> = manifest.fields.iter().map(|field| field.key.as_str()).collect();
        assert_eq!(&keys, wanted, "{} fields", manifest.id);
    }
}
