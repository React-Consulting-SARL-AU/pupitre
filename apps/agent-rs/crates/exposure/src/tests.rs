use std::collections::BTreeMap;
use std::sync::Arc;

use modtest::{Passing, TranscriptOptions};
use modules::Registry;
use state::{FollowOptions, Options, Reader};
use time::Duration;

use crate::{caddy, cloudflare, register_commands};

fn registry() -> Arc<Registry> {
    let mut registry = Registry::new();
    registry.register(Passing::new("core.system"));
    registry.register(cloudflare::Module);
    registry.register(caddy::Module);

    Arc::new(registry)
}

#[test]
fn transcripts() {
    modtest::run_transcripts(
        "internal/modules/exposure/testdata",
        &TranscriptOptions {
            registry: registry(),
            register: Some(Box::new(|server, engine| {
                register_commands(server, engine.clone());

                let quick: state::Sleep = Arc::new(|_| {});
                let reader = Reader::from_engine(
                    engine,
                    Options {
                        follow: FollowOptions { limit: Duration::nanoseconds(-1), sleep: Some(quick.clone()), ..FollowOptions::default() },
                        self_pid: Some(Arc::new(|| 900)),
                        sleep: Some(quick),
                        ..Options::default()
                    },
                );

                state::register_commands(server, Arc::new(reader));
            })),
        },
    );
}

#[test]
fn the_manifests_match_the_catalog() {
    let fields = BTreeMap::from([
        (cloudflare::ID, vec!["domain", "name_prefix", "name_suffix", "account_tag", "tunnel_id", "tunnel_secret"]),
        (caddy::ID, vec!["domain", "name_prefix", "name_suffix", "email", "http_port", "https_port"]),
    ]);

    for module in registry().all() {
        let manifest = module.manifest();

        let Some(wanted) = fields.get(manifest.id.as_str()) else {
            continue;
        };

        contract::validate_value("Manifest", &manifest).unwrap_or_else(|error| panic!("{}: {error}", manifest.id));
        assert_eq!(manifest.category, "exposure", "{} belongs to the exposure category", manifest.id);

        let keys: Vec<&str> = manifest.fields.iter().map(|field| field.key.as_str()).collect();
        assert_eq!(&keys, wanted, "{} fields", manifest.id);
    }
}

#[test]
fn the_two_exposures_conflict() {
    let all = [cloudflare::ID, caddy::ID];

    for id in all {
        let module = registry().get(id).unwrap();

        let others: Vec<&str> = all.iter().copied().filter(|candidate| *candidate != id).collect();
        let mut conflicts = module.manifest().conflicts;
        conflicts.sort();

        assert_eq!(conflicts, others, "{id} must conflict with the other exposures");
    }
}

#[test]
fn tailscale_validates_against_the_contract() {
    contract::validate_value("Manifest", &modules::Module::manifest(&crate::tailscale::Module)).unwrap();
}
