#![allow(clippy::unwrap_used)]

mod common;

use std::fs;

use common::{open_vault, sealed_vault};
use pupitre_data::connections::{ConnectionAccount, Connections};
use pupitre_data::vault::StoreError;
use serde_json::{Value, json};

fn account(id: &str, name: &str) -> ConnectionAccount {
    ConnectionAccount {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}

#[test]
fn keeps_one_token_per_provider_with_the_account_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let connections = Connections::new(dir.path());
    let mut vault = sealed_vault();

    connections
        .connect(
            &mut vault,
            "github",
            "ghp_de_test",
            Some(&account("42", "ada")),
            None,
        )
        .unwrap();
    connections
        .connect(
            &mut vault,
            "neon",
            "neon_de_test",
            Some(&account("u-1", "ada@test")),
            None,
        )
        .unwrap();

    assert_eq!(
        connections.token(&vault, "github").unwrap().as_deref(),
        Some("ghp_de_test")
    );
    assert_eq!(
        connections.token(&vault, "neon").unwrap().as_deref(),
        Some("neon_de_test")
    );
    assert_eq!(
        connections.account("github").unwrap(),
        Some(account("42", "ada"))
    );
    assert!(
        !fs::read_to_string(dir.path().join("github.json"))
            .unwrap()
            .contains("ghp_de_test")
    );
    assert!(!dir.path().join("github.token").exists());
}

#[test]
fn forgets_a_provider_without_touching_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let connections = Connections::new(dir.path());
    let mut vault = sealed_vault();

    connections
        .connect(
            &mut vault,
            "github",
            "ghp",
            Some(&account("42", "ada")),
            None,
        )
        .unwrap();
    connections
        .connect(
            &mut vault,
            "cloudflare",
            "cf",
            Some(&account("acc", "Atelier")),
            None,
        )
        .unwrap();
    connections.clear(&mut vault, "github").unwrap();

    assert!(!connections.holds("github"));
    assert_eq!(connections.token(&vault, "github").unwrap(), None);
    assert_eq!(
        connections.token(&vault, "cloudflare").unwrap().as_deref(),
        Some("cf")
    );
}

#[test]
fn holds_a_token_nobody_can_name() {
    let dir = tempfile::tempdir().unwrap();
    let connections = Connections::new(dir.path());
    let mut vault = sealed_vault();

    connections
        .connect(&mut vault, "1password", "ops", None, None)
        .unwrap();

    assert!(connections.holds("1password"));
    assert_eq!(connections.account("1password").unwrap(), None);
    assert_eq!(
        connections.token(&vault, "1password").unwrap().as_deref(),
        Some("ops")
    );
}

#[test]
fn remembers_the_account_when_the_computer_has_no_keychain() {
    let dir = tempfile::tempdir().unwrap();
    let connections = Connections::new(dir.path());
    let mut vault = open_vault();

    connections
        .connect(
            &mut vault,
            "github",
            "ghp",
            Some(&account("42", "ada")),
            None,
        )
        .unwrap();

    assert!(!vault.sealed());
    assert!(connections.holds("github"));
    assert_eq!(
        connections.account("github").unwrap(),
        Some(account("42", "ada"))
    );
    assert_eq!(
        connections.token(&vault, "github").unwrap().as_deref(),
        Some("ghp")
    );
}

#[test]
fn keeps_beside_the_token_what_is_not_a_secret() {
    let dir = tempfile::tempdir().unwrap();
    let connections = Connections::new(dir.path());
    let mut vault = sealed_vault();
    let settings = json!({ "bucket": "pupitre-backups", "endpoint": "https://acme.example" });

    connections
        .connect(
            &mut vault,
            "backup",
            "s3-secret",
            Some(&account("pupitre-backups", "pupitre-backups")),
            settings.as_object().cloned(),
        )
        .unwrap();

    assert_eq!(
        connections.settings("backup").unwrap().map(Value::Object),
        Some(settings)
    );
    assert_eq!(connections.settings("github").unwrap(), None);
}

#[test]
fn reads_back_the_cloudflare_account_written_by_a_previous_version() {
    let dir = tempfile::tempdir().unwrap();
    let connections = Connections::new(dir.path());
    fs::write(
        dir.path().join("cloudflare.json"),
        r#"{"connection":{"accountId":"acc-1","accountName":"Atelier Ada"}}"#,
    )
    .unwrap();

    assert!(connections.holds("cloudflare"));
    assert_eq!(
        connections.account("cloudflare").unwrap(),
        Some(account("acc-1", "Atelier Ada"))
    );
    assert_eq!(
        serde_json::from_str::<Value>(
            &fs::read_to_string(dir.path().join("cloudflare.json")).unwrap()
        )
        .unwrap(),
        json!({ "connection": { "id": "acc-1", "name": "Atelier Ada" }, "version": 1 })
    );
    assert!(dir.path().join("cloudflare.json.r0").exists());
}

#[test]
fn writes_each_record_with_its_revision_in_electrons_shape() {
    let dir = tempfile::tempdir().unwrap();
    let connections = Connections::new(dir.path());
    let mut vault = sealed_vault();

    connections
        .connect(
            &mut vault,
            "github",
            "ghp",
            Some(&account("42", "ada")),
            None,
        )
        .unwrap();

    let path = dir.path().join("github.json");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n  \"version\": 1,\n  \"connection\": {\n    \"id\": \"42\",\n    \"name\": \"ada\"\n  }\n}\n"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn refuses_a_kind_outside_the_catalogue() {
    let dir = tempfile::tempdir().unwrap();
    let connections = Connections::new(dir.path());

    assert!(matches!(
        connections.account("../servers"),
        Err(StoreError::ConnectionKind)
    ));
    assert!(!connections.holds("../servers"));
}
