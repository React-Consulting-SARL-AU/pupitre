use std::io::{self, Cursor, Read};
use std::time::Duration;

use contract::ErrorCode;
use s3::fake::Fake;
use tempfile::TempDir;

use super::*;
use crate::archive::{self, Source, WHOLE};
use crate::seal::{decode_key, recipient_of};
use crate::testing::{decoded, go_vectors, vector_tree};

fn keys() -> ([u8; 32], [u8; 32]) {
    let private = decode_key(&go_vectors().private_key).unwrap();
    let recipient = decode_key(&recipient_of(&private).unwrap()).unwrap();

    (private, recipient)
}

fn opened(sealed: &[u8], private: &[u8]) -> Vec<u8> {
    let mut plain = Vec::new();
    open_part(Cursor::new(sealed), private).unwrap().read_to_end(&mut plain).unwrap();

    plain
}

#[test]
fn a_part_go_sealed_opens_to_the_archive_go_wrote() {
    let vectors = go_vectors();
    let private = decode_key(&vectors.private_key).unwrap();

    assert_eq!(opened(&decoded(&vectors.part), &private), decoded(&vectors.tree));
}

#[test]
fn a_tree_goes_up_sealed_and_comes_back_whole() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("tree");
    vector_tree(&root);

    let source = Source { root: root.to_string_lossy().into_owned(), entries: vec![WHOLE.into()], ..Source::default() };
    let (private, recipient) = keys();

    let bucket = Fake::new("backups");
    let client = s3::Client { part_bytes: 256, ..bucket.client(true) };

    let uploaded = upload_sealed(&client, "pupitre/srv/one/project-tree.pupitre", &recipient, |out| archive::write(out, &source)).unwrap();
    assert!(bucket.calls("UploadPart") > 1, "a part larger than one upload part goes in several");

    let part = BackupPart { key: "project-tree.pupitre".into(), bytes: uploaded.bytes, sha256: uploaded.sha256, ..BackupPart::default() };
    let mut sealed = Vec::new();
    download(&client, "pupitre/srv/one", &part, &mut sealed).unwrap();

    let mut written = Vec::new();
    archive::write(&mut written, &source).unwrap();

    assert_eq!(opened(&sealed, &private), written);
    assert_eq!(measure(Cursor::new(&sealed), &private, &part.key).unwrap(), written.len() as u64);
}

#[derive(Debug)]
struct Died(io::Error);

impl From<io::Error> for Died {
    fn from(error: io::Error) -> Died {
        Died(error)
    }
}

#[test]
fn a_producer_that_dies_leaves_nothing_in_the_bucket() {
    let (_, recipient) = keys();
    let bucket = Fake::new("backups");
    let client = s3::Client { part_bytes: 1024, ..bucket.client(true) };

    let outcome = upload_sealed(&client, "k/broken.pupitre", &recipient, |out| {
        for at in 0..64u32 {
            out.write_all(&at.to_be_bytes().repeat(256))?;
        }

        Err(Died(io::Error::other("pg_dump died")))
    });

    match outcome {
        Err(StreamError::Producer(Died(error))) => assert_eq!(error.to_string(), "pg_dump died"),
        other => panic!("got {other:?}, want the producer's error"),
    }

    assert_eq!(bucket.open_uploads(), 0, "the upload of a broken stream must be aborted");
    assert_eq!(bucket.object("k/broken.pupitre"), None);
}

#[test]
fn a_bucket_that_gives_up_stops_the_producer_and_is_the_error() {
    let (_, recipient) = keys();
    let bucket = Fake::new("backups");
    let client = s3::Client { part_bytes: 1024, ..bucket.client(true) };

    for _ in 0..3 {
        bucket.refuse("UploadPart", 500, "InternalError");
    }

    let outcome = upload_sealed(&client, "k/refused.pupitre", &recipient, |out| -> Result<(), io::Error> {
        let noise: Vec<u8> = (0..1 << 20).map(|at: u32| (at.wrapping_mul(2_654_435_761) >> 13) as u8).collect();

        out.write_all(&noise)
    });

    match outcome {
        Err(StreamError::Upload(error)) => assert_eq!(error.kind(), s3::Kind::Other, "{error}"),
        other => panic!("got {other:?}, want the bucket's refusal"),
    }

    assert_eq!(bucket.open_uploads(), 0);
}

#[test]
fn a_part_that_is_missing_altered_or_longer_is_corrupt() {
    let bucket = Fake::new("backups");
    let client = bucket.client(true);
    let content = b"sealed bytes";
    let part = BackupPart {
        key: "home.pupitre".into(),
        bytes: content.len() as i64,
        sha256: crate::archive::hex(&Sha256::digest(content)),
        ..BackupPart::default()
    };

    let corrupt_code = |outcome: Result<(), protocol::Error>| outcome.unwrap_err().code;

    assert_eq!(corrupt_code(download(&client, "p/id", &part, &mut Vec::new())), ErrorCode::BackupCorrupt, "absent");

    bucket.put_object("p/id/home.pupitre", b"sealed bytez", s3::fake::NOW);
    assert_eq!(corrupt_code(download(&client, "p/id", &part, &mut Vec::new())), ErrorCode::BackupCorrupt, "altered");

    bucket.put_object("p/id/home.pupitre", b"sealed bytes and then some", s3::fake::NOW);
    let mut into = Vec::new();
    assert_eq!(corrupt_code(download(&client, "p/id", &part, &mut into)), ErrorCode::BackupCorrupt, "longer");
    assert_eq!(into.len(), content.len() + 1, "past its length, not one more byte lands");

    bucket.put_object("p/id/home.pupitre", content, s3::fake::NOW);
    download(&client, "p/id", &part, &mut Vec::new()).unwrap();

    bucket.refuse("GetObject", 403, "AccessDenied");
    assert_eq!(corrupt_code(download(&client, "p/id", &part, &mut Vec::new())), ErrorCode::StorageRefused, "a refusal is the storage's");
}

#[test]
fn a_part_that_does_not_open_is_corrupt() {
    let (private, _) = keys();

    let error = measure(Cursor::new(b"not a backup at all, not even close to it, no no no"), &private, "home.pupitre").unwrap_err();

    assert_eq!(error.code, ErrorCode::BackupCorrupt);
}

#[test]
fn a_download_is_bounded_and_grows_with_the_part() {
    let (small, large) = (part_deadline(1 << 10), part_deadline(10 << 30));

    assert_eq!(small, PART_FLOOR);
    assert!(large > small && large <= Duration::from_secs(12 * 3600), "{large:?}");
}
