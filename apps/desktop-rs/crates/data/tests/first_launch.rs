#![allow(clippy::unwrap_used)]

mod electron;

use std::fs;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use electron::{fixture, mac, put, seal};
use pupitre_data::first_launch::{
    KeychainPrompt, MARKER, Offer, Platform, decline, pending, plan, run,
};
use pupitre_data::import::{Outcome, SecretId};
use pupitre_data::secrets::{MemorySecretStore, SecretStore, StoreSink, account_of};

#[test]
fn plans_what_will_be_taken_and_the_keychain_prompt_without_unsealing() {
    let app_data = tempfile::tempdir().unwrap();
    let source = fixture(app_data.path());

    let planned = plan(&source, Platform::Mac);

    assert_eq!(
        planned.inventory.stores,
        vec!["preferences.json", "servers.json"]
    );
    assert_eq!(planned.inventory.keys, vec!["keys/srv-1", "keys/srv-1.pub"]);
    assert!(planned.inventory.known_hosts);
    assert_eq!(planned.inventory.sealed.len(), 3);
    assert_eq!(
        planned.prompt,
        Some(KeychainPrompt::MacKeychain {
            item: "@pupitre/desktop Safe Storage".to_owned()
        })
    );
    assert_eq!(plan(&source, Platform::Windows).prompt, None);
}

#[test]
fn announces_the_secret_service_only_for_values_sealed_with_it() {
    let app_data = tempfile::tempdir().unwrap();
    let source = fixture(app_data.path());

    assert_eq!(plan(&source, Platform::Linux).prompt, None);

    let mut keyring = seal("x");
    keyring[2] = b'1';
    put(
        &source.path,
        "access/srv-1.json",
        format!(
            r#"{{"device":"k1","keys":{{"k1":"{}"}}}}"#,
            BASE64.encode(keyring)
        )
        .as_bytes(),
    );

    assert_eq!(
        plan(&source, Platform::Linux).prompt,
        Some(KeychainPrompt::SecretService {
            application: "@pupitre/desktop".to_owned()
        })
    );
}

#[test]
fn offers_the_import_until_it_ran_once() {
    let app_data = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    fixture(app_data.path());
    fs::create_dir_all(app_data.path().join("Pupitre Dev")).unwrap();

    let plans = pending(
        app_data.path(),
        destination.path(),
        Platform::Mac,
        Offer::AtLaunch,
    )
    .unwrap();

    assert_eq!(plans.len(), 1);

    let mut store = MemorySecretStore::default();
    let result = run(
        &plans[0],
        destination.path(),
        &mac(),
        &mut StoreSink { store: &mut store },
    )
    .unwrap();

    assert_eq!(
        result.report.outcome("account.token"),
        Some(&Outcome::Taken)
    );
    assert_eq!(
        store
            .get(&account_of(&SecretId::AccountToken))
            .unwrap()
            .as_deref(),
        Some("account-secret")
    );
    assert!(result.local_storage.is_none());
    assert!(destination.path().join(MARKER).exists());
    assert!(
        pending(
            app_data.path(),
            destination.path(),
            Platform::Mac,
            Offer::AtLaunch
        )
        .unwrap()
        .is_empty()
    );
}

#[test]
fn a_declined_import_stays_quiet_at_launch_and_runs_on_demand() {
    let app_data = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    fixture(app_data.path());

    decline(destination.path()).unwrap();

    let at_launch = pending(
        app_data.path(),
        destination.path(),
        Platform::Mac,
        Offer::AtLaunch,
    )
    .unwrap();
    let on_demand = pending(
        app_data.path(),
        destination.path(),
        Platform::Mac,
        Offer::OnDemand,
    )
    .unwrap();

    assert!(at_launch.is_empty());
    assert_eq!(on_demand.len(), 1);
    assert!(
        fs::read_to_string(destination.path().join(MARKER))
            .unwrap()
            .contains("\"declined\": true")
    );

    let mut store = MemorySecretStore::default();
    run(
        &on_demand[0],
        destination.path(),
        &mac(),
        &mut StoreSink { store: &mut store },
    )
    .unwrap();

    let marker = fs::read_to_string(destination.path().join(MARKER)).unwrap();
    assert!(marker.contains("\"from\""));
    assert!(!marker.contains("declined"));
}
