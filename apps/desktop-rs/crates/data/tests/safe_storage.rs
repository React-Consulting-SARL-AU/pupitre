#![allow(clippy::unwrap_used)]

use std::cell::RefCell;

use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use pupitre_data::safe_storage::{
    Dpapi, ElectronUnsealer, SafeStoragePasswords, Scheme, UnsealError, derive_key,
    windows_master_key,
};

const PASSWORD: &str = "c2VjcmV0LWtleQ==";

#[derive(Default)]
struct FakePasswords {
    asked: RefCell<Vec<String>>,
}

impl SafeStoragePasswords for FakePasswords {
    fn password(&self, app_name: &str) -> Option<String> {
        self.asked.borrow_mut().push(app_name.to_owned());

        (app_name == "Pupitre").then(|| PASSWORD.to_owned())
    }
}

fn seal(prefix: &[u8], password: &str, iterations: u32, plain: &str) -> Vec<u8> {
    let key = derive_key(password, iterations);
    let mut buffer = vec![0u8; plain.len() + 16];
    let sealed = cbc::Encryptor::<aes::Aes128>::new(&key.into(), &[b' '; 16].into())
        .encrypt_padded_b2b_mut::<Pkcs7>(plain.as_bytes(), &mut buffer)
        .unwrap()
        .to_vec();

    [prefix, &sealed].concat()
}

fn mac<'a>(passwords: &'a FakePasswords, app_name: &str) -> ElectronUnsealer<'a> {
    ElectronUnsealer::new(Scheme::Mac {
        passwords,
        app_name: app_name.to_owned(),
    })
}

#[test]
fn derives_chromiums_known_linux_key() {
    assert_eq!(
        derive_key("peanuts", 1),
        [
            0xfd, 0x62, 0x1f, 0xe5, 0xa2, 0xb4, 0x02, 0x53, 0x9d, 0xfa, 0x14, 0x7c, 0xa9, 0x27,
            0x27, 0x78
        ]
    );
}

#[test]
fn unseals_mac_values_asking_the_keychain_once() {
    let passwords = FakePasswords::default();
    let unsealer = mac(&passwords, "Pupitre");

    assert_eq!(
        unsealer
            .unseal(&seal(b"v10", PASSWORD, 1003, "pupitre_token_ABC"))
            .unwrap(),
        "pupitre_token_ABC"
    );
    assert_eq!(
        unsealer
            .unseal(&seal(b"v10", PASSWORD, 1003, "second"))
            .unwrap(),
        "second"
    );
    assert_eq!(passwords.asked.borrow().as_slice(), &["Pupitre".to_owned()]);
}

#[test]
fn names_the_missing_password_and_asks_no_more() {
    let passwords = FakePasswords::default();
    let unsealer = mac(&passwords, "Pupitre Dev");
    let missing = Err(UnsealError::NoPassword {
        app_name: "Pupitre Dev".to_owned(),
    });

    assert_eq!(unsealer.unseal(&seal(b"v10", "x", 1003, "t")), missing);
    assert_eq!(unsealer.unseal(&seal(b"v10", "x", 1003, "t")), missing);
    assert_eq!(passwords.asked.borrow().len(), 1);
}

#[test]
fn refuses_a_value_sealed_with_another_key_or_scheme() {
    let passwords = FakePasswords::default();
    let unsealer = mac(&passwords, "Pupitre");

    assert_eq!(
        unsealer.unseal(&seal(b"v10", "other", 1003, "t")),
        Err(UnsealError::WrongKey)
    );
    assert_eq!(
        unsealer.unseal(b"v11whatever"),
        Err(UnsealError::UnknownPrefix)
    );
}

#[test]
fn unseals_both_linux_schemes_by_their_prefix() {
    let passwords = FakePasswords::default();
    let unsealer = ElectronUnsealer::new(Scheme::Linux {
        passwords: Some(&passwords),
        app_name: "Pupitre".to_owned(),
    });

    assert_eq!(
        unsealer
            .unseal(&seal(b"v10", "peanuts", 1, "sudo-pass"))
            .unwrap(),
        "sudo-pass"
    );
    assert_eq!(
        unsealer
            .unseal(&seal(b"v11", PASSWORD, 1, "token"))
            .unwrap(),
        "token"
    );
}

#[test]
fn without_a_secret_service_only_basic_linux_values_open() {
    let unsealer = ElectronUnsealer::new(Scheme::Linux {
        passwords: None,
        app_name: "Pupitre".to_owned(),
    });

    assert!(unsealer.unseal(&seal(b"v10", "peanuts", 1, "a")).is_ok());
    assert_eq!(
        unsealer.unseal(&seal(b"v11", PASSWORD, 1, "b")),
        Err(UnsealError::NoPassword {
            app_name: "Pupitre".to_owned()
        })
    );
}

struct FakeDpapi;

impl Dpapi for FakeDpapi {
    fn unprotect(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        sealed.strip_prefix(b"sealed:").map(<[u8]>::to_vec)
    }
}

#[test]
fn unseals_windows_values_with_the_local_state_key() {
    let key = [7u8; 32];
    let encoded = BASE64.encode([b"DPAPIsealed:".as_slice(), &key].concat());
    let local_state = format!(r#"{{"os_crypt":{{"encrypted_key":"{encoded}"}}}}"#);

    let found = windows_master_key(&local_state, &FakeDpapi).unwrap();
    assert_eq!(found, key);

    let nonce = [3u8; 12];
    let sealed = Aes256Gcm::new(&key.into())
        .encrypt(Nonce::from_slice(&nonce), b"conn-token".as_slice())
        .unwrap();
    let value = [b"v10".as_slice(), &nonce, &sealed].concat();

    assert_eq!(
        ElectronUnsealer::new(Scheme::Windows { key: Some(found) })
            .unseal(&value)
            .unwrap(),
        "conn-token"
    );
    assert_eq!(
        ElectronUnsealer::new(Scheme::Windows { key: Some([0; 32]) }).unseal(&value),
        Err(UnsealError::WrongKey)
    );
    assert_eq!(
        ElectronUnsealer::new(Scheme::Windows { key: None }).unseal(&value),
        Err(UnsealError::NoWindowsKey)
    );
    assert_eq!(windows_master_key("{}", &FakeDpapi), None);
}
