use std::io::{self, Cursor, Read};
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::fake::{Fake, NOW};
use crate::{Client, Kind, UploadError};

const READ_DEADLINE: Duration = Duration::from_secs(60);

fn digest(content: &[u8]) -> String {
    crate::sign::hex(&Sha256::digest(content))
}

fn read_back(client: &Client, key: &str) -> Vec<u8> {
    let mut back = Vec::new();
    client.get(key, READ_DEADLINE).unwrap().read_to_end(&mut back).unwrap();

    back
}

#[test]
fn a_key_is_escaped_as_the_signature_names_it() {
    let client = Client {
        endpoint: "https://acc.r2.cloudflarestorage.com/".into(),
        bucket: "backups".into(),
        path_style: true,
        ..Client::default()
    };

    let target = client.address("pupitre/srv 1/a+b$.pupitre", false).unwrap();
    assert_eq!(target.host, "acc.r2.cloudflarestorage.com");
    assert_eq!(target.path, "/backups/pupitre/srv%201/a%2Bb%24.pupitre");

    let virtual_hosted = Client { path_style: false, ..client };
    let target = virtual_hosted.address("", true).unwrap();
    assert_eq!(target.host, "backups.acc.r2.cloudflarestorage.com");
    assert_eq!(target.path, "/");
}

#[test]
fn an_endpoint_without_host_is_refused_before_any_request() {
    let error = Client { endpoint: "r2.example".into(), ..Client::default() }.address("x", false).err().unwrap();
    assert!(error.contains("endpoint"), "{error}");

    let ftp = Client { endpoint: "ftp://r2.example".into(), ..Client::default() };
    assert!(ftp.address("x", false).is_err());
}

#[test]
fn a_small_object_goes_in_one_put() {
    for path_style in [true, false] {
        let fake = Fake::new("backups");
        let client = fake.client(path_style);

        client.head_bucket().unwrap_or_else(|error| panic!("path style {path_style}: {error}"));

        let content = b"a small part";
        let uploaded = client.upload("pupitre/srv/one.pupitre", &mut Cursor::new(content)).unwrap();

        assert_eq!(uploaded.bytes, content.len() as i64);
        assert_eq!(uploaded.sha256, digest(content));
        assert_eq!((fake.calls("PutObject"), fake.calls("CreateMultipartUpload")), (1, 0), "a small object must go in one PUT");
    }
}

#[test]
fn a_large_stream_goes_in_equal_parts_and_comes_back_whole() {
    let fake = Fake::new("backups");
    let client = Client { part_bytes: 1024, ..fake.client(true) };

    let content = b"0123456789".repeat(350);
    let mut stream = Cursor::new(&content[..7]).chain(Cursor::new(&content[7..]));

    let uploaded = client.upload("k/big.pupitre", &mut stream).unwrap();

    assert_eq!(uploaded.sha256, digest(&content));
    assert_eq!((fake.calls("UploadPart"), fake.calls("CompleteMultipartUpload")), (4, 1));
    assert_eq!(read_back(&client, "k/big.pupitre"), content, "the object read back is not what was sent");
}

#[test]
fn a_stream_of_exactly_one_part_still_completes() {
    let fake = Fake::new("backups");
    let client = Client { part_bytes: 1024, ..fake.client(true) };

    let content = vec![7; 1024];
    client.upload("k/exact.pupitre", &mut Cursor::new(&content)).unwrap();

    assert_eq!((fake.calls("UploadPart"), fake.calls("PutObject")), (1, 0));
    assert_eq!(fake.object("k/exact.pupitre"), Some(content));
}

#[test]
fn a_part_is_retried_then_the_upload_aborted_when_it_keeps_failing() {
    let fake = Fake::new("backups");
    let client = Client { part_bytes: 1024, ..fake.client(true) };
    let content = vec![b'x'; 2500];

    fake.refuse("UploadPart", 503, "SlowDown");
    client.upload("k/retried.pupitre", &mut Cursor::new(&content)).expect("one refusal must be retried");

    for _ in 0..3 {
        fake.refuse("UploadPart", 500, "InternalError");
    }

    assert!(client.upload("k/failed.pupitre", &mut Cursor::new(&content)).is_err(), "three refusals of the same part must fail the upload");
    assert_eq!((fake.open_uploads(), fake.calls("AbortMultipartUpload")), (0, 1), "a failed upload must be aborted");
    assert_eq!(fake.object("k/failed.pupitre"), None, "a failed upload must leave no object");
}

#[test]
fn a_completion_whose_answer_was_lost_is_found_in_place() {
    let fake = Fake::new("backups");
    let client = Client { part_bytes: 1024, ..fake.client(true) };
    let content = vec![b'x'; 2500];

    fake.lose("CompleteMultipartUpload");

    let uploaded = client.upload("k/landed.pupitre", &mut Cursor::new(&content)).expect("the object is whole in the bucket");

    assert_eq!(fake.object("k/landed.pupitre"), Some(content.clone()));
    assert_eq!(uploaded.bytes, content.len() as i64);
    assert_eq!((fake.calls("CompleteMultipartUpload"), fake.calls("HeadObject"), fake.calls("AbortMultipartUpload")), (2, 1, 0));
}

#[test]
fn an_upload_the_bucket_no_longer_knows_still_fails() {
    let fake = Fake::new("backups");
    let client = Client { part_bytes: 1024, ..fake.client(true) };

    fake.refuse("CompleteMultipartUpload", 404, "NoSuchUpload");

    let error = client.upload("k/gone.pupitre", &mut Cursor::new(vec![b'x'; 2500])).unwrap_err();
    assert_eq!(error.kind(), Kind::NoKey, "an upload with nothing in place is a failure: {error}");
}

struct Failing;

impl Read for Failing {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("pg_dump died"))
    }
}

#[test]
fn a_stream_that_breaks_leaves_nothing_behind() {
    let fake = Fake::new("backups");
    let client = Client { part_bytes: 1024, ..fake.client(true) };

    let mut broken = Cursor::new(vec![b'y'; 3000]).chain(Failing);

    match client.upload("k/broken.pupitre", &mut broken) {
        Err(UploadError::Source(error)) => assert_eq!(error.to_string(), "pg_dump died"),
        other => panic!("got {other:?}, want the producer's error"),
    }

    assert_eq!(fake.open_uploads(), 0, "the upload of a broken stream must be aborted");
}

#[test]
fn a_copy_stays_inside_the_bucket() {
    let fake = Fake::new("backups");
    let client = fake.client(false);
    fake.put_object("pupitre/srv/old/project-a.pupitre", b"sealed bytes", NOW);

    client.copy("pupitre/srv/old/project-a.pupitre", "pupitre/srv/new/project-a.pupitre", 12).unwrap();

    assert_eq!(fake.object("pupitre/srv/new/project-a.pupitre").as_deref(), Some(&b"sealed bytes"[..]));
    assert_eq!(fake.calls("CopyObject"), 1);

    let error = client.copy("pupitre/srv/gone.pupitre", "pupitre/srv/x.pupitre", 1).unwrap_err();
    assert_eq!(error.kind(), Kind::NoKey, "a copy of a missing object: {error}");
}

#[test]
fn a_listing_walks_every_page() {
    let fake = Fake::new("backups");
    let client = fake.client(true);

    for key in ["p/s/1/manifest.json", "p/s/1/setup.pupitre", "p/s/2/setup.pupitre", "p/s/3/manifest.json", "p/s/3/home.pupitre", "p/other"]
    {
        fake.put_object(key, key.as_bytes(), NOW);
    }

    let (objects, _) = client.list("p/s/", "").unwrap();
    assert_eq!(objects.len(), 5);
    assert_eq!((objects[0].key.as_str(), objects[0].size, objects[0].last_modified), ("p/s/1/manifest.json", 19, NOW));

    let (_, prefixes) = client.list("p/s/", "/").unwrap();
    assert_eq!(prefixes, ["p/s/1/", "p/s/2/", "p/s/3/"]);
}

#[test]
fn abandoned_uploads_are_listed_and_aborted() {
    let fake = Fake::new("backups");
    let client = fake.client(true);
    let initiated = NOW - time::Duration::hours(48);
    let id = fake.begin("p/s/9/project-x.pupitre", initiated);

    let uploads = client.uploads("p/s/").unwrap();
    assert_eq!(uploads.len(), 1);
    assert_eq!(
        (uploads[0].upload_id.as_str(), uploads[0].key.as_str(), uploads[0].initiated),
        (id.as_str(), "p/s/9/project-x.pupitre", initiated)
    );

    client.abort(&uploads[0].key, &uploads[0].upload_id).unwrap();
    assert_eq!(fake.open_uploads(), 0);
}

#[test]
fn refusals_are_read_for_what_they_mean() {
    for (status, code, kind) in [
        (403, "AccessDenied", Kind::Denied),
        (404, "NoSuchBucket", Kind::NoBucket),
        (403, "RequestTimeTooSkewed", Kind::Skewed),
        (403, "InvalidAccessKeyId", Kind::BadKey),
        (301, "PermanentRedirect", Kind::WrongRegion),
    ] {
        let fake = Fake::new("backups");
        fake.refuse("PutObject", status, code);

        let error = fake.client(true).put("k", b"x", "").unwrap_err();
        assert_eq!(error.kind(), kind, "{code}: {error}");
    }

    let fake = Fake::new("backups");
    let wrong_secret = Client { secret_access_key: "not the secret".into(), ..fake.client(true) };
    let error = wrong_secret.head_bucket().unwrap_err();
    assert_eq!(error.kind(), Kind::Denied, "a HEAD refused for its signature reads as denied: {error}");

    let elsewhere = Client { bucket: "another".into(), ..fake.client(true) };
    let error = elsewhere.head_bucket().unwrap_err();
    assert_eq!(error.kind(), Kind::NoBucket, "an unknown bucket: {error}");

    let unreachable = Client {
        endpoint: "http://127.0.0.1:1".into(),
        bucket: "b".into(),
        backoff: Some(Arc::new(|_| Duration::ZERO)),
        ..Client::default()
    };
    let error = unreachable.head_bucket().unwrap_err();
    assert_eq!(error.kind(), Kind::Unreachable, "a closed port: {error}");
}

#[test]
fn a_client_within_a_limit_stops_there_across_its_calls() {
    let fake = Fake::new("backups");

    let spent = fake.client(true).within(Duration::ZERO);
    let error = spent.head_bucket().unwrap_err();
    assert_eq!(error.kind(), Kind::Unreachable, "{error}");
    assert_eq!(fake.calls("HeadBucket"), 0, "a spent deadline sends nothing");

    let patient = Client { backoff: Some(Arc::new(|_| Duration::from_secs(60))), ..fake.client(true) }.within(Duration::from_secs(5));
    fake.refuse("PutObject", 503, "SlowDown");

    let started = std::time::Instant::now();
    let error = patient.put("k", b"x", "").unwrap_err();
    assert_eq!(error.code, "SlowDown");
    assert!(started.elapsed() < Duration::from_secs(5), "a retry wait past the deadline is not waited");
    assert_eq!(fake.calls("PutObject"), 1);

    patient.put("k", b"x", "").unwrap();
}

#[test]
fn a_refusal_reads_as_go_writes_it() {
    let fake = Fake::new("backups");
    fake.refuse("PutObject", 403, "AccessDenied");

    let error = fake.client(true).put("k", b"x", "").unwrap_err();

    assert_eq!(error.to_string(), "PutObject: AccessDenied (403): refused by the fake bucket");
}
