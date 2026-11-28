#![allow(clippy::unwrap_used)]

mod common;

use std::fs;

use common::{open_vault, sealed_vault};
use pupitre_data::access::AccessVault;

const SERVER: &str = "srv-1";

#[test]
fn finds_its_keys_again_at_the_next_launch_with_only_ids_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = sealed_vault();
    let mut access = AccessVault::new(dir.path());

    access
        .keep(&mut vault, SERVER, "k1", "ppk_device", true)
        .unwrap();
    access
        .keep(&mut vault, SERVER, "k2", "ppk_other", false)
        .unwrap();

    let written = fs::read_to_string(dir.path().join("srv-1.json")).unwrap();
    assert!(!written.contains("ppk_"));
    assert_eq!(
        written,
        "{\n  \"version\": 0,\n  \"device\": \"k1\",\n  \"keys\": {\n    \"k1\": \"access.srv-1.k1\",\n    \"k2\": \"access.srv-1.k2\"\n  }\n}\n"
    );

    let mut reopened = AccessVault::new(dir.path());
    assert_eq!(
        reopened.key(&vault, SERVER, "k2").unwrap().as_deref(),
        Some("ppk_other")
    );
    assert_eq!(
        reopened.device_key(&vault, SERVER).unwrap().as_deref(),
        Some("ppk_device")
    );
    assert_eq!(reopened.held(&vault, SERVER).unwrap(), vec!["k1", "k2"]);
}

#[test]
fn forgets_a_revoked_key_here_or_from_another_computer() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = sealed_vault();
    let mut access = AccessVault::new(dir.path());

    access.keep(&mut vault, SERVER, "a", "ppk_a", true).unwrap();
    access
        .keep(&mut vault, SERVER, "b", "ppk_b", false)
        .unwrap();
    access.forget(&mut vault, SERVER, "a").unwrap();

    assert_eq!(access.held(&vault, SERVER).unwrap(), vec!["b"]);
    assert_eq!(access.device_key(&vault, SERVER).unwrap(), None);

    access.keep_only(&mut vault, SERVER, &[]).unwrap();

    assert!(access.held(&vault, SERVER).unwrap().is_empty());
    assert!(
        AccessVault::new(dir.path())
            .held(&vault, SERVER)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn without_a_keychain_keeps_keys_for_the_run_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = open_vault();
    let mut access = AccessVault::new(dir.path());

    access.keep(&mut vault, SERVER, "k1", "ppk", true).unwrap();

    assert_eq!(
        access.device_key(&vault, SERVER).unwrap().as_deref(),
        Some("ppk")
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn clears_a_server_and_drops_a_listed_key_the_keychain_lost() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = sealed_vault();
    let mut access = AccessVault::new(dir.path());

    access.keep(&mut vault, SERVER, "k1", "ppk", true).unwrap();
    access.clear(&mut vault, SERVER).unwrap();

    assert!(!dir.path().join("srv-1.json").exists());

    fs::write(
        dir.path().join("srv-1.json"),
        r#"{"device":"k9","keys":{"k9":"access.srv-1.k9"}}"#,
    )
    .unwrap();

    assert!(
        AccessVault::new(dir.path())
            .held(&vault, SERVER)
            .unwrap()
            .is_empty()
    );
}
