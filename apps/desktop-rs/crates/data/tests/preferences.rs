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
        "{\n  \"version\": 5,\n  \"launchAtLogin\": false,\n  \"localAgents\": true,\n  \"localAgentsUnattended\": false,\n  \"notifications\": false,\n  \"zoom\": 1.0\n}\n"
    );
    assert!(dir.path().join("preferences.json.r1").exists());
}

#[test]
fn a_file_from_before_the_zoom_opens_at_actual_size_and_keeps_a_zoom_once_set() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preferences.json");
    fs::write(&path, r#"{"version":4,"notifications":true}"#).unwrap();

    let mut store = PreferencesStore::open(&path).unwrap();

    assert_eq!(store.read().zoom, 1.);

    store.set(|preferences| preferences.zoom = 1.2).unwrap();

    assert_eq!(PreferencesStore::open(&path).unwrap().read().zoom, 1.2);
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
