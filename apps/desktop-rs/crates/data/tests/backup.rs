#![allow(clippy::unwrap_used)]

mod common;

use std::fs;

use common::{open_vault, sealed_vault};
use pupitre_data::backup::{
    BackupConnectionView, BackupStorage, HeldBackup, backup_view_of, checked_connection_input,
    held_backup, keep_backup,
};
use pupitre_data::connections::Connections;
use serde_json::{Value, json};

const RECIPIENT: &str = "MTIzNDU2Nzg5MDEyMzQ1Njc4OTAxMjM0NTY3ODkwMTI=";
const SALT: &str = "AAECAwQFBgcICQoLDA0ODw==";

fn view() -> BackupConnectionView {
    BackupConnectionView {
        storage: BackupStorage {
            endpoint: "https://acme.r2.cloudflarestorage.com".to_owned(),
            region: "auto".to_owned(),
            bucket: "pupitre-backups".to_owned(),
            prefix: "pupitre".to_owned(),
            path_style: true,
            access_key_id: "AKIA-E2E".to_owned(),
        },
        recipient: RECIPIENT.to_owned(),
        kdf_salt: SALT.to_owned(),
    }
}

fn settings(value: Value) -> serde_json::Map<String, Value> {
    value.as_object().cloned().unwrap()
}

#[test]
fn keeps_the_bucket_beside_a_secret_key_that_stays_in_the_keychain() {
    let dir = tempfile::tempdir().unwrap();
    let connections = Connections::new(dir.path());
    let mut vault = sealed_vault();

    keep_backup(&connections, &mut vault, &view(), "s3-secret").unwrap();

    assert_eq!(
        held_backup(&connections, &vault).unwrap(),
        Some(HeldBackup {
            view: view(),
            secret: "s3-secret".to_owned()
        })
    );

    let written = fs::read_to_string(dir.path().join("backup.json")).unwrap();
    assert!(!written.contains("s3-secret"));
    assert_eq!(
        serde_json::from_str::<Value>(&written).unwrap(),
        json!({
            "version": 1,
            "connection": { "id": "pupitre-backups", "name": "pupitre-backups" },
            "settings": {
                "access_key_id": "AKIA-E2E",
                "bucket": "pupitre-backups",
                "endpoint": "https://acme.r2.cloudflarestorage.com",
                "path_style": true,
                "prefix": "pupitre",
                "region": "auto",
                "recipient": RECIPIENT,
                "kdf_salt": SALT
            }
        })
    );
}

#[test]
fn holds_nothing_without_the_secret_key_or_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let connections = Connections::new(dir.path());

    assert_eq!(held_backup(&connections, &sealed_vault()).unwrap(), None);

    keep_backup(&connections, &mut open_vault(), &view(), "s3-secret").unwrap();

    assert_eq!(held_backup(&connections, &sealed_vault()).unwrap(), None);
}

#[test]
fn reads_only_complete_settings_with_a_well_formed_identity() {
    let good = json!({
        "access_key_id": "AKIA-E2E", "bucket": "pupitre-backups",
        "endpoint": "https://acme.r2.cloudflarestorage.com", "path_style": true,
        "prefix": "pupitre", "region": "auto", "recipient": RECIPIENT, "kdf_salt": SALT
    });

    assert_eq!(backup_view_of(&settings(good.clone())), Some(view()));

    for (key, broken) in [
        ("path_style", json!("yes")),
        ("recipient", json!("short")),
        ("kdf_salt", json!("not base64 at all!!!!!!!")),
        ("bucket", json!(null)),
    ] {
        let mut changed = settings(good.clone());
        changed.insert(key.to_owned(), broken);

        assert_eq!(backup_view_of(&changed), None, "{key}");
    }
}

#[test]
fn trims_the_form_and_drops_blank_secrets() {
    let input = checked_connection_input(&json!({
        "access_key_id": " AKIA ", "bucket": "b", "endpoint": "https://e", "path_style": false,
        "prefix": "", "region": "auto", "secret_access_key": "   ", "passphrase": " keep spaces "
    }))
    .unwrap();

    assert_eq!(input.storage.access_key_id, "AKIA");
    assert_eq!(input.secret_access_key, None);
    assert_eq!(input.passphrase.as_deref(), Some(" keep spaces "));
    assert_eq!(checked_connection_input(&json!({ "bucket": "b" })), None);
}
