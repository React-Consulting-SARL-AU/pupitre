use std::io::{self, Cursor, Read, Write};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;

use super::*;
use crate::seal::key::{decode_key, derive, normalize};

#[derive(Deserialize)]
struct Fixtures {
    kdf: Vec<Kdf>,
    containers: Vec<Container>,
    refusals: Vec<Refusal>,
}

#[derive(Deserialize)]
struct Kdf {
    passphrase: String,
    normalized: String,
    salt: String,
    iterations: u32,
    private_key: String,
    recipient: String,
}

#[derive(Deserialize)]
struct Container {
    name: String,
    private_key: String,
    recipient: String,
    ephemeral_private_key: String,
    nonce_prefix: String,
    chunk_bytes: usize,
    plaintext: String,
    sealed: String,
}

#[derive(Deserialize)]
struct Refusal {
    name: String,
    private_key: String,
    sealed: String,
}

fn load() -> Fixtures {
    let raw = std::fs::read(golden::go_agent().join("internal/contract/backup.fixtures.json")).unwrap();

    serde_json::from_slice(&raw).unwrap()
}

fn decoded(value: &str) -> Vec<u8> {
    STANDARD.decode(value).unwrap()
}

fn open(sealed: &[u8], private: &[u8]) -> io::Result<Vec<u8>> {
    let mut opened = Vec::new();
    Reader::new(Cursor::new(sealed), private)?.read_to_end(&mut opened)?;

    Ok(opened)
}

#[test]
fn the_passphrase_derives_the_identity_of_the_laptop() {
    for vector in load().kdf {
        assert_eq!(normalize(&vector.passphrase).unwrap(), vector.normalized, "{:?}", vector.passphrase);

        let identity = derive(&vector.passphrase, &vector.salt, vector.iterations).unwrap();

        assert_eq!(STANDARD.encode(identity.private_key), vector.private_key, "{:?}", vector.passphrase);
        assert_eq!(identity.recipient, vector.recipient, "{:?}", vector.passphrase);
    }
}

#[test]
fn a_decomposed_accent_composes_as_the_laptop_does() {
    assert_eq!(normalize("  cafe\u{301} ").unwrap(), "caf\u{E9}");

    for passphrase in ["q\u{301}", "\u{301}e", "\u{5E9}\u{5C1}\u{5DC}", "\u{915}\u{93F}", "a\u{20DD}"] {
        assert_eq!(normalize(passphrase), Err(SealError::Decomposed), "{passphrase:?}: a mark the table does not compose must be refused");
    }
}

#[test]
fn sealing_matches_every_vector_byte_for_byte() {
    for vector in load().containers {
        let options = Options {
            ephemeral_private_key: Some(decoded(&vector.ephemeral_private_key).try_into().unwrap()),
            nonce_prefix: Some(decoded(&vector.nonce_prefix).try_into().unwrap()),
            chunk_bytes: vector.chunk_bytes,
        };

        let plaintext = decoded(&vector.plaintext);
        let mut out = Vec::new();

        let mut writer = Writer::new(&mut out, &decoded(&vector.recipient), options).unwrap();
        for piece in [&plaintext[..plaintext.len() / 3], &plaintext[plaintext.len() / 3..]] {
            writer.write_all(piece).unwrap();
        }
        writer.close().unwrap();
        writer.close().unwrap();

        assert_eq!(STANDARD.encode(&out), vector.sealed, "{}", vector.name);
        assert_eq!(open(&decoded(&vector.sealed), &decoded(&vector.private_key)).unwrap(), plaintext, "{}", vector.name);
    }
}

#[test]
fn every_refusal_is_refused() {
    let expected = [SealError::DoesNotOpen, SealError::DoesNotOpen, SealError::DoesNotOpen, SealError::HeaderOnly];

    for (vector, want) in load().refusals.into_iter().zip(expected) {
        let error = open(&decoded(&vector.sealed), &decoded(&vector.private_key)).expect_err(&vector.name);

        assert_eq!(refusal(&error), Some(&want), "{}: {error}", vector.name);
    }
}

#[test]
fn a_real_seal_round_trips_across_many_chunks() {
    let identity = derive("correct horse battery staple", "lneDgZnxLTb17pcdSfaKvA==", 1000).unwrap();
    let recipient = decode_key(&identity.recipient).unwrap();
    let plaintext = b"pupitre ".repeat(40_000);

    let mut out = Vec::new();
    let mut writer = Writer::new(&mut out, &recipient, Options { chunk_bytes: 4096, ..Options::default() }).unwrap();
    io::copy(&mut Cursor::new(&plaintext), &mut writer).unwrap();
    writer.close().unwrap();

    assert_eq!(open(&out, &identity.private_key).unwrap(), plaintext, "round trip lost the plaintext");

    let mut again = Vec::new();
    let mut writer = Writer::new(&mut again, &recipient, Options { chunk_bytes: 4096, ..Options::default() }).unwrap();
    writer.write_all(&plaintext).unwrap();
    writer.close().unwrap();

    assert_ne!(again, out, "a real seal draws its ephemeral key and nonce prefix afresh");
}

#[test]
fn another_key_and_a_foreign_file_are_refused() {
    let error = open(b"not a backup at all, not even close to it, no no no", &[0; 32]).unwrap_err();
    assert_eq!(refusal(&error), Some(&SealError::NotABackup));

    assert_eq!(decode_key("c2hvcnQ="), Err(SealError::KeySize));
    assert_eq!(recipient_of(&[1; 31]), Err(SealError::KeySize));
    assert!(matches!(derive("x", "not base64!", 1), Err(SealError::Salt(_))));

    let error = Writer::new(Vec::new(), &[0; 32], Options::default()).err().unwrap();
    assert_eq!(refusal(&error), Some(&SealError::LowOrder), "a low-order recipient yields no secret");

    let error = Writer::new(Vec::new(), &[9; 32], Options { chunk_bytes: 1, ..Options::default() }).err().unwrap();
    assert_eq!(refusal(&error), Some(&SealError::ChunkSize));
}
