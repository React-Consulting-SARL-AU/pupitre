#![allow(clippy::unwrap_used)]

mod common;

use common::{open_vault, sealed_vault};
use pupitre_data::import::{SecretId, SecretSink};
use pupitre_data::secrets::{MemorySecretStore, SecretStore, StoreSink, account_of};

#[test]
fn names_each_secret_with_a_stable_keychain_account() {
    assert_eq!(account_of(&SecretId::AccountToken), "account.token");
    assert_eq!(
        account_of(&SecretId::ConnectionToken("cloudflare".to_owned())),
        "connection.cloudflare"
    );
    assert_eq!(
        account_of(&SecretId::SudoPassword("srv-1".to_owned())),
        "sudo.srv-1"
    );
    assert_eq!(
        account_of(&SecretId::AccessKey {
            server: "srv-1".to_owned(),
            key: "k1".to_owned()
        }),
        "access.srv-1.k1"
    );
}

#[test]
fn the_importer_sink_writes_into_the_store_and_sees_what_it_holds() {
    let mut store = MemorySecretStore::default();
    let mut sink = StoreSink { store: &mut store };

    assert!(!sink.has(&SecretId::AccountToken));
    sink.put(SecretId::AccountToken, "t".to_owned()).unwrap();
    assert!(sink.has(&SecretId::AccountToken));
    assert_eq!(store.get("account.token").unwrap(), Some("t".to_owned()));
}

#[test]
fn the_vault_keeps_forgets_and_reads_through_the_keychain() {
    let mut vault = sealed_vault();
    let id = SecretId::SudoPassword("srv-1".to_owned());

    vault.keep(&id, "pw").unwrap();
    assert_eq!(vault.secret(&id).unwrap(), Some("pw".to_owned()));

    vault.forget(&id).unwrap();
    assert_eq!(vault.secret(&id).unwrap(), None);
}

#[test]
fn without_a_keychain_a_secret_lasts_for_the_run_only() {
    let mut vault = open_vault();

    vault.keep(&SecretId::AccountToken, "t").unwrap();
    assert_eq!(
        vault.secret(&SecretId::AccountToken).unwrap(),
        Some("t".to_owned())
    );

    vault.forget(&SecretId::AccountToken).unwrap();
    assert_eq!(vault.secret(&SecretId::AccountToken).unwrap(), None);
}
