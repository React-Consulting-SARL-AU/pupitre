#![allow(clippy::unwrap_used)]

use std::fs;

use pupitre_data::account::{AccountRecord, AccountStore};
use serde_json::json;

#[test]
fn migrates_an_old_record_and_writes_it_back_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("account.json");
    fs::write(
        &path,
        r#"{"identity":{"id":"u_1","entitlement":"grace"},"device":null,"checkedAt":"2026-09-01"}"#,
    )
    .unwrap();

    let mut store = AccountStore::open(&path);
    let record = store.record().unwrap();

    assert_eq!(record.identity.as_ref().unwrap()["license"], json!("grace"));
    assert_eq!(record.checked_at.as_deref(), Some("2026-09-01"));
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .starts_with("{\n  \"version\": 3,")
    );
    assert!(dir.path().join("account.json.r0").exists());
}

#[test]
fn a_sign_out_leaves_neither_the_record_nor_its_copies() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("account.json");
    fs::write(&path, r#"{"identity":{"id":"u_1"}}"#).unwrap();

    let mut store = AccountStore::open(&path);
    store.record().unwrap();
    store.clear().unwrap();

    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    assert_eq!(store.record().unwrap(), AccountRecord::default());
}

#[test]
fn holds_a_record_for_the_run_when_a_newer_file_refuses_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("account.json");
    fs::write(&path, r#"{"version":9}"#).unwrap();

    let mut store = AccountStore::open(&path);
    let record = AccountRecord {
        checked_at: Some("now".to_owned()),
        ..AccountRecord::default()
    };
    store.remember(record.clone()).unwrap();

    assert_eq!(store.record().unwrap(), record);
    assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"version":9}"#);
}

#[test]
fn carries_keys_it_does_not_name_through_a_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("account.json");
    fs::write(
        &path,
        r#"{"version":3,"later":{"a":1},"identity":null,"device":null,"checkedAt":null}"#,
    )
    .unwrap();

    let mut store = AccountStore::open(&path);
    let mut record = store.record().unwrap();
    record.checked_at = Some("now".to_owned());
    store.remember(record).unwrap();

    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n  \"version\": 3,\n  \"checkedAt\": \"now\",\n  \"device\": null,\n  \"identity\": null,\n  \"later\": {\n    \"a\": 1\n  }\n}\n"
    );
}
