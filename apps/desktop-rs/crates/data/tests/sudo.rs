#![allow(clippy::unwrap_used)]

mod common;

use common::{open_vault, sealed_vault};
use pupitre_data::sudo::{SudoPasswordState, SudoVault};
use pupitre_data::vault::StoreError;

const PASSWORD: &str = "s3cr3t-sudo";

#[test]
fn keeps_a_servers_password_in_the_keychain() {
    let mut vault = sealed_vault();
    let mut sudo = SudoVault { vault: &mut vault };

    sudo.keep("srv-1", PASSWORD).unwrap();

    assert_eq!(sudo.password("srv-1").unwrap().as_deref(), Some(PASSWORD));
    assert_eq!(
        sudo.state("srv-1").unwrap(),
        SudoPasswordState {
            held: true,
            kept: true
        }
    );
}

#[test]
fn without_a_keychain_keeps_it_for_the_session_and_says_so() {
    let mut vault = open_vault();
    let mut sudo = SudoVault { vault: &mut vault };

    sudo.keep("srv-1", PASSWORD).unwrap();

    assert_eq!(sudo.password("srv-1").unwrap().as_deref(), Some(PASSWORD));
    assert_eq!(
        sudo.state("srv-1").unwrap(),
        SudoPasswordState {
            held: true,
            kept: false
        }
    );
    assert_eq!(
        SudoVault {
            vault: &mut open_vault()
        }
        .password("srv-1")
        .unwrap(),
        None
    );
}

#[test]
fn knows_nothing_of_a_server_it_was_not_entrusted_with_and_forgets_one_removed() {
    let mut vault = sealed_vault();
    let mut sudo = SudoVault { vault: &mut vault };

    assert_eq!(
        sudo.state("srv-2").unwrap(),
        SudoPasswordState {
            held: false,
            kept: false
        }
    );

    sudo.keep("srv-1", PASSWORD).unwrap();
    sudo.forget("srv-1").unwrap();

    assert_eq!(sudo.password("srv-1").unwrap(), None);
}

#[test]
fn refuses_an_id_that_would_escape_its_namespace() {
    let mut vault = sealed_vault();
    let mut sudo = SudoVault { vault: &mut vault };

    assert!(matches!(
        sudo.keep("../account", PASSWORD),
        Err(StoreError::ServerId)
    ));
    assert_eq!(sudo.password("../account").unwrap(), None);
}
