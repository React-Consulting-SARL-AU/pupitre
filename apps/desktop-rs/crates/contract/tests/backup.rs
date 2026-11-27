use std::path::PathBuf;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use pupitre_contract::backup::{
    BACKUP_NAME_MAX, SealOptions, derive_backup_identity, draw_backup_salt, is_backup_name,
    normalize_passphrase, open_backup, recipient_of, seal_backup,
};
use pupitre_contract::schema::AGENT_CONTRACT_DIR;
use serde_json::Value;

fn fixtures() -> Value {
    let path = PathBuf::from(AGENT_CONTRACT_DIR).join("backup.fixtures.json");

    serde_json::from_str(&std::fs::read_to_string(path).unwrap_or_default()).unwrap_or_default()
}

fn bytes(value: &Value) -> Vec<u8> {
    STANDARD
        .decode(value.as_str().unwrap_or_default())
        .unwrap_or_else(|error| panic!("{value}: {error}"))
}

fn key(value: &Value) -> [u8; 32] {
    bytes(value)
        .try_into()
        .unwrap_or_else(|_| panic!("{value} is not 32 bytes"))
}

#[test]
fn a_passphrase_derives_the_identity_the_agent_derives() {
    for case in fixtures()["kdf"].as_array().cloned().unwrap_or_default() {
        let passphrase = case["passphrase"].as_str().unwrap_or_default();
        let iterations = case["iterations"].as_u64().unwrap_or_default() as u32;
        let identity = derive_backup_identity(passphrase, &bytes(&case["salt"]), iterations);

        assert_eq!(
            normalize_passphrase(passphrase),
            case["normalized"].as_str().unwrap_or_default()
        );
        assert_eq!(
            identity.private_key,
            key(&case["private_key"]),
            "{passphrase}"
        );
        assert_eq!(identity.recipient, key(&case["recipient"]), "{passphrase}");
    }
}

#[test]
fn every_container_seals_byte_for_byte_and_opens_back() {
    for case in fixtures()["containers"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let name = case["name"].as_str().unwrap_or_default();
        let private = key(&case["private_key"]);
        let plaintext = bytes(&case["plaintext"]);
        let options = SealOptions {
            ephemeral_private_key: key(&case["ephemeral_private_key"]),
            nonce_prefix: bytes(&case["nonce_prefix"])
                .try_into()
                .unwrap_or_else(|_| panic!("{name}: nonce prefix")),
            chunk_bytes: case["chunk_bytes"].as_u64().unwrap_or_default() as u32,
        };

        assert_eq!(recipient_of(&private), key(&case["recipient"]), "{name}");
        assert_eq!(
            seal_backup(&plaintext, &key(&case["recipient"]), &options),
            bytes(&case["sealed"]),
            "{name}"
        );
        assert_eq!(
            open_backup(&bytes(&case["sealed"]), &private),
            Ok(plaintext),
            "{name}"
        );
    }
}

#[test]
fn a_cut_altered_or_foreign_container_never_opens() {
    for case in fixtures()["refusals"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let name = case["name"].as_str().unwrap_or_default();

        assert!(
            open_backup(&bytes(&case["sealed"]), &key(&case["private_key"])).is_err(),
            "{name}"
        );
    }

    assert!(open_backup(b"PUPITRE", &[0; 32]).is_err());
}

#[test]
fn a_backup_name_is_bounded_and_has_no_control_character_nor_space_at_its_ends() {
    assert_eq!(BACKUP_NAME_MAX, 80);
    assert!(is_backup_name("Avant la migration"));
    assert!(is_backup_name("é"));
    assert!(is_backup_name(&"x".repeat(80)));

    for refused in [
        "",
        " lead",
        "trail ",
        "tab\there",
        "line\nbreak",
        "\u{7f}",
        &"x".repeat(81),
    ] {
        assert!(!is_backup_name(refused), "{refused:?}");
    }
}

#[test]
fn a_salt_is_drawn_at_the_contract_s_length() {
    let mut calls = 0;
    let salt = draw_backup_salt(&mut |bytes| {
        calls += 1;
        bytes.fill(7);
    });

    assert_eq!(salt, vec![7; 16]);
    assert_eq!(calls, 1);
}
