use std::io::Write;

use backup::seal;
use flate2::Compression;
use flate2::write::GzEncoder;

use super::{Captured, Setup};

const FIXTURE_PASSPHRASE: &str = "correct horse battery staple";
const FIXTURE_SALT: &str = "lneDgZnxLTb17pcdSfaKvA==";
const FIXTURE_PRIVATE: &str = "3/kJOuP+i9Ij0TrB+P4qgR/v3lb1+P8Tc5eNFVeKsEk=";
const FIXTURE_RECIPIENT: &str = "A10gydBSR5g4m/L8q8Msuz7sSJNSPyytp4QgelrXxEw=";

fn sealed_part(dir: &tempfile::TempDir, plain: &str) -> String {
    let recipient = seal::decode_key(FIXTURE_RECIPIENT).unwrap();

    let sealed = Captured::default();
    let mut writer = seal::Writer::new(sealed.clone(), &recipient, seal::Options::default()).unwrap();
    {
        let mut zipped = GzEncoder::new(&mut writer, Compression::default());
        zipped.write_all(plain.as_bytes()).unwrap();
        zipped.finish().unwrap();
    }
    writer.close().unwrap();

    let path = dir.path().join("db-postgres-shop.pupitre");
    std::fs::write(&path, sealed.bytes()).unwrap();

    path.to_string_lossy().into_owned()
}

fn open(args: &[&str], secret: &str) -> (i32, String, String) {
    let ran = Setup::new().run_with(&[&["backup", "open"], args].concat(), format!("{secret}\n").as_bytes());

    (ran.code, ran.stdout, ran.stderr)
}

#[test]
fn a_part_opens_without_pupitre_from_the_passphrase_or_the_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = sealed_part(&dir, "PGDMP the dump");

    let (code, out, stderr) = open(&[&format!("--salt={FIXTURE_SALT}"), &path], FIXTURE_PASSPHRASE);
    assert!(code == 0 && out == "PGDMP the dump", "by passphrase: {code} {out} {stderr}");

    let (code, out, stderr) = open(&["--private-key", &path], FIXTURE_PRIVATE);
    assert!(code == 0 && out == "PGDMP the dump", "by key: {code} {out} {stderr}");
}

#[test]
fn a_wrong_passphrase_or_a_foreign_file_is_said_as_such() {
    let dir = tempfile::tempdir().unwrap();
    let path = sealed_part(&dir, "PGDMP the dump");

    let (code, out, _) = open(&[&format!("--salt={FIXTURE_SALT}"), "--iterations=1000", &path], FIXTURE_PASSPHRASE);
    assert!(code == 1 && out.is_empty(), "another key: {code} {out}");

    let foreign = dir.path().join("notes.txt");
    std::fs::write(&foreign, "nothing sealed in here, only words and more words").unwrap();

    let (code, _, stderr) = open(&["--private-key", &foreign.to_string_lossy()], FIXTURE_PRIVATE);
    assert!(code == 1 && !stderr.is_empty(), "a foreign file: {code} {stderr}");

    let (code, _, _) = open(&[&path], FIXTURE_PASSPHRASE);
    assert_eq!(code, 2, "without a salt nor a key, the usage");
}
