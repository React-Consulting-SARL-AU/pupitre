use std::fs;
use std::path::Path;

use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use pupitre_data::import::{ElectronFolder, PRODUCTION_NAME};
use pupitre_data::safe_storage::{ElectronUnsealer, SafeStoragePasswords, Scheme, derive_key};

const PASSWORD: &str = "fixture-password";

struct FakePasswords;

impl SafeStoragePasswords for FakePasswords {
    fn password(&self, app_name: &str) -> Option<String> {
        (app_name == PRODUCTION_NAME).then(|| PASSWORD.to_owned())
    }
}

pub fn mac() -> ElectronUnsealer<'static> {
    ElectronUnsealer::new(Scheme::Mac {
        passwords: &FakePasswords,
        app_name: PRODUCTION_NAME.to_owned(),
    })
}

pub fn seal(plain: &str) -> Vec<u8> {
    let key = derive_key(PASSWORD, 1003);
    let mut buffer = vec![0u8; plain.len() + 16];
    let sealed = cbc::Encryptor::<aes::Aes128>::new(&key.into(), &[b' '; 16].into())
        .encrypt_padded_b2b_mut::<Pkcs7>(plain.as_bytes(), &mut buffer)
        .unwrap()
        .to_vec();

    [b"v10".as_slice(), &sealed].concat()
}

pub fn put(root: &Path, relative: &str, bytes: &[u8]) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// A synthetic production folder: stores, a key pair, known hosts, and secrets sealed as Electron does on macOS.
pub fn fixture(app_data: &Path) -> ElectronFolder {
    let root = app_data.join(PRODUCTION_NAME);

    put(&root, "servers.json", br#"{"version":4,"servers":[]}"#);
    put(&root, "preferences.json", br#"{"version":4}"#);
    put(&root, "Local State", b"{}");
    put(
        &root,
        "keys/srv-1",
        b"-----BEGIN OPENSSH PRIVATE KEY-----\n",
    );
    put(&root, "keys/srv-1.pub", b"ssh-ed25519 AAAA pupitre\n");
    put(
        &root,
        "ssh/known_hosts",
        b"[203.0.113.10]:22 ssh-ed25519 AAAA\n",
    );
    put(&root, "ssh/config", b"Host pupitre-srv-1\n");
    put(&root, "account.token", &seal("account-secret"));
    put(&root, "cloudflare.token", &seal("cf-secret"));
    put(&root, "sudo/srv-1.password", &seal("sudo-secret"));

    ElectronFolder {
        path: root,
        app_name: PRODUCTION_NAME,
    }
}
