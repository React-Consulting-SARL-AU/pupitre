#![allow(clippy::unwrap_used)]

use std::fs;

use pupitre_data::preferences::{Preferences, PreferencesStore};

#[test]
fn starts_from_the_defaults_without_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = PreferencesStore::open(dir.path().join("preferences.json")).unwrap();

    assert_eq!(store.read(), Preferences::default());
    assert!(store.read().notifications);
}

#[test]
fn reads_an_electron_file_and_writes_the_same_shape_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preferences.json");
    fs::write(
        &path,
        r#"{"version":1,"notifications":false,"launchAtLogin":"yes"}"#,
    )
    .unwrap();

    let mut store = PreferencesStore::open(&path).unwrap();

    assert!(!store.read().notifications);
    assert!(!store.read().launch_at_login);

    store
        .set(|preferences| preferences.local_agents = true)
        .unwrap();

    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n  \"version\": 4,\n  \"launchAtLogin\": false,\n  \"localAgents\": true,\n  \"localAgentsUnattended\": false,\n  \"notifications\": false\n}\n"
    );
    assert!(dir.path().join("preferences.json.r1").exists());
}

#[test]
fn keeps_a_newer_file_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preferences.json");
    fs::write(&path, r#"{"version":9,"notifications":false}"#).unwrap();

    let mut store = PreferencesStore::open(&path).unwrap();
    store
        .set(|preferences| preferences.notifications = true)
        .unwrap();

    assert!(store.read().notifications);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        r#"{"version":9,"notifications":false}"#
    );
}
