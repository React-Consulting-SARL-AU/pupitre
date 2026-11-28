#![allow(clippy::unwrap_used)]

mod electron;

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use electron::{fixture, mac, put, seal};
use pupitre_data::import::{
    DEVELOPMENT_NAME, Importer, Outcome, PRODUCTION_NAME, SecretId, SecretSink, electron_folders,
};

#[derive(Default)]
struct MemorySink(HashMap<SecretId, String>);

impl SecretSink for MemorySink {
    fn has(&self, id: &SecretId) -> bool {
        self.0.contains_key(id)
    }

    fn put(&mut self, id: SecretId, value: String) -> Result<(), String> {
        self.0.insert(id, value);

        Ok(())
    }
}

fn snapshot(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];

    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();

            if path.is_dir() {
                pending.push(path);
            } else {
                found.push((
                    path.to_string_lossy().into_owned(),
                    fs::read(&path).unwrap(),
                ));
            }
        }
    }
    found.sort();

    found
}

#[test]
fn finds_the_production_folder_then_every_dev_variant() {
    let app_data = tempfile::tempdir().unwrap();

    for name in [
        "@pupitre/desktop",
        "Pupitre",
        "Pupitre Dev",
        "Pupitre Dev (app.pupitre.studio)",
        "Pupitre Devious",
        "Other",
    ] {
        fs::create_dir_all(app_data.path().join(name)).unwrap();
    }

    let found = electron_folders(app_data.path()).unwrap();
    let names: Vec<(String, &str)> = found
        .iter()
        .map(|folder| {
            (
                folder
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                folder.app_name,
            )
        })
        .collect();

    assert_eq!(
        names,
        vec![
            ("desktop".to_owned(), PRODUCTION_NAME),
            ("Pupitre Dev".to_owned(), DEVELOPMENT_NAME),
            (
                "Pupitre Dev (app.pupitre.studio)".to_owned(),
                DEVELOPMENT_NAME
            ),
        ]
    );
}

#[test]
fn finds_nothing_without_an_app_data_folder() {
    let app_data = tempfile::tempdir().unwrap();

    assert!(
        electron_folders(&app_data.path().join("missing"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn takes_stores_keys_known_hosts_and_unsealed_secrets() {
    let app_data = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let source = fixture(app_data.path());
    let mut sink = MemorySink::default();

    let report = Importer {
        source: &source,
        destination: destination.path(),
        unsealer: &mac(),
    }
    .run(&mut sink);

    for taken in [
        "servers.json",
        "preferences.json",
        "keys/srv-1",
        "keys/srv-1.pub",
        "ssh/known_hosts",
        "account.token",
        "cloudflare.token",
        "sudo/srv-1.password",
    ] {
        assert_eq!(report.outcome(taken), Some(&Outcome::Taken), "{taken}");
    }

    assert_eq!(
        fs::read(destination.path().join("keys/srv-1")).unwrap(),
        b"-----BEGIN OPENSSH PRIVATE KEY-----\n"
    );
    assert!(!destination.path().join("ssh/config").exists());
    assert!(!destination.path().join("Local State").exists());
    assert!(!destination.path().join("account.token").exists());
    assert_eq!(sink.0[&SecretId::AccountToken], "account-secret");
    assert_eq!(
        sink.0[&SecretId::ConnectionToken("cloudflare".to_owned())],
        "cf-secret"
    );
    assert_eq!(
        sink.0[&SecretId::SudoPassword("srv-1".to_owned())],
        "sudo-secret"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mode = fs::metadata(destination.path().join("keys/srv-1"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn a_second_run_takes_nothing_and_keeps_what_the_new_app_holds() {
    let app_data = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let source = fixture(app_data.path());
    let mut sink = MemorySink::default();
    let importer = Importer {
        source: &source,
        destination: destination.path(),
        unsealer: &mac(),
    };

    importer.run(&mut sink);
    fs::write(
        destination.path().join("servers.json"),
        r#"{"version":4,"changed":true}"#,
    )
    .unwrap();

    let report = importer.run(&mut sink);

    assert!(
        report
            .items
            .iter()
            .all(|item| matches!(item.outcome, Outcome::Skipped(_)))
    );
    assert_eq!(
        fs::read_to_string(destination.path().join("servers.json")).unwrap(),
        r#"{"version":4,"changed":true}"#
    );
}

#[test]
fn never_changes_the_electron_folder() {
    let app_data = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let source = fixture(app_data.path());
    let before = snapshot(app_data.path());

    Importer {
        source: &source,
        destination: destination.path(),
        unsealer: &mac(),
    }
    .run(&mut MemorySink::default());

    assert_eq!(snapshot(app_data.path()), before);
}

#[test]
fn reports_a_secret_it_cannot_unseal_and_carries_on() {
    let app_data = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let source = fixture(app_data.path());
    put(&source.path, "github.token", b"v10garbage-not-a-block");
    let mut sink = MemorySink::default();

    let report = Importer {
        source: &source,
        destination: destination.path(),
        unsealer: &mac(),
    }
    .run(&mut sink);

    assert!(matches!(
        report.outcome("github.token"),
        Some(Outcome::Failed(_))
    ));
    assert_eq!(report.outcome("account.token"), Some(&Outcome::Taken));
}

#[test]
fn moves_each_access_key_to_the_keychain_and_lists_the_ids_in_electrons_shape() {
    let app_data = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let source = fixture(app_data.path());
    let sealed = BASE64.encode(seal("pk_live_device"));
    put(
        &source.path,
        "access/srv-1.json",
        format!(r#"{{"version":0,"device":"k1","keys":{{"k1":"{sealed}","k2":"%%%"}}}}"#)
            .as_bytes(),
    );
    let mut sink = MemorySink::default();

    let report = Importer {
        source: &source,
        destination: destination.path(),
        unsealer: &mac(),
    }
    .run(&mut sink);

    let key = |id: &str| SecretId::AccessKey {
        server: "srv-1".to_owned(),
        key: id.to_owned(),
    };

    assert_eq!(sink.0[&key("k1")], "pk_live_device");
    assert!(!sink.0.contains_key(&key("k2")));
    assert!(matches!(
        report.outcome("access/srv-1.json#k2"),
        Some(Outcome::Failed(_))
    ));
    assert_eq!(report.outcome("access/srv-1.json"), Some(&Outcome::Taken));
    assert_eq!(
        fs::read_to_string(destination.path().join("access/srv-1.json")).unwrap(),
        "{\n  \"version\": 0,\n  \"device\": \"k1\",\n  \"keys\": {\n    \"k1\": \"access.srv-1.k1\"\n  }\n}\n"
    );
}

#[test]
fn points_each_imported_key_path_at_the_new_folder() {
    let app_data = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let source = fixture(app_data.path());
    let inside = source.path.join("keys").join("srv-1");
    put(
        &source.path,
        "servers.json",
        serde_json::json!({
            "version": 4,
            "servers": [
                { "id": "srv-1", "keyPath": inside },
                { "id": "srv-2", "keyPath": "/elsewhere/id" },
            ],
        })
        .to_string()
        .as_bytes(),
    );

    Importer {
        source: &source,
        destination: destination.path(),
        unsealer: &mac(),
    }
    .run(&mut MemorySink::default());

    let written: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(destination.path().join("servers.json")).unwrap())
            .unwrap();

    assert_eq!(
        written["servers"][0]["keyPath"],
        destination
            .path()
            .join("keys")
            .join("srv-1")
            .to_string_lossy()
            .as_ref()
    );
    assert_eq!(written["servers"][1]["keyPath"], "/elsewhere/id");
}

#[test]
fn reads_local_storage_from_the_electron_folder_and_says_when_there_is_none() {
    let app_data = tempfile::tempdir().unwrap();
    let source = fixture(app_data.path());
    let importer = Importer {
        source: &source,
        destination: app_data.path(),
        unsealer: &mac(),
    };

    assert!(importer.local_storage().is_err());

    put(&source.path, "Local Storage/leveldb/000001.ldb", b"table");

    let read = importer.local_storage().unwrap();
    assert_eq!(read.unreadable, vec!["000001.ldb"]);
    assert!(read.values.is_empty());
}
