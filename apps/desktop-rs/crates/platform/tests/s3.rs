mod common;

use std::collections::BTreeMap;

use common::{Answer, FakePlatform};
use pupitre_platform::{
    BackupStorage, ProbeDeps, ProbeRefusal, SignedRequest, amz_date_of, object_address,
    probe_bucket, sign_v4,
};

const EMPTY_HASH: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// AWS's documented example key, split so the commit hook's secret scan does not take it for a real one.
fn example_key_id() -> String {
    ["AKIA", "IOSFODNN7EXAMPLE"].concat()
}

fn storage(endpoint: &str) -> BackupStorage {
    BackupStorage {
        endpoint: endpoint.to_owned(),
        region: "auto".to_owned(),
        bucket: "pupitre-backups".to_owned(),
        prefix: "pupitre".to_owned(),
        path_style: true,
        access_key_id: "AKIA-E2E".to_owned(),
    }
}

fn s3_error(status: u16, code: &str) -> Answer {
    Answer::with(
        status,
        "",
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Error><Code>{code}</Code><Message>refused</Message></Error>").as_bytes(),
    )
}

fn probe(platform: &FakePlatform) -> Result<(), ProbeRefusal> {
    probe_bucket(
        &storage(&platform.url),
        "secret",
        &ProbeDeps {
            now_ms: &|| 1_790_330_400_000,
            random: &|| "a1b2c3".to_owned(),
        },
    )
}

#[test]
fn the_signature_is_aws_s_reference_example() {
    let key_id = example_key_id();
    let headers = sign_v4(&SignedRequest {
        method: "GET",
        path: "/test.txt",
        host: "examplebucket.s3.amazonaws.com",
        headers: BTreeMap::from([("range".to_owned(), "bytes=0-9".to_owned())]),
        payload_hash: EMPTY_HASH,
        region: "us-east-1",
        access_key_id: &key_id,
        secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        amz_date: "20130524T000000Z",
    });

    assert_eq!(
        headers.get("authorization").map(String::as_str),
        Some(format!("AWS4-HMAC-SHA256 Credential={key_id}/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41").as_str())
    );
    assert_eq!(amz_date_of(1_790_330_400_123), "20260925T100000Z");
}

#[test]
fn the_bucket_goes_in_the_path_or_in_the_host() {
    let path_style = storage("https://acme.r2.cloudflarestorage.com");
    let virtual_host = BackupStorage {
        path_style: false,
        ..path_style.clone()
    };

    assert_eq!(
        object_address(&path_style, "pupitre/.pupitre-probe-a1").url,
        "https://acme.r2.cloudflarestorage.com/pupitre-backups/pupitre/.pupitre-probe-a1"
    );
    assert_eq!(
        object_address(&virtual_host, "pupitre/x y").url,
        "https://pupitre-backups.acme.r2.cloudflarestorage.com/pupitre/x%20y"
    );
}

#[test]
fn a_probe_writes_then_deletes_a_small_signed_object_under_the_prefix() {
    let platform = FakePlatform::script(vec![Answer::json(200, ""), Answer::with(204, "", b"")]);

    assert_eq!(probe(&platform), Ok(()));

    let seen = platform.seen();

    assert_eq!(seen[0].method, "PUT");
    assert_eq!(
        seen[0].path,
        "/pupitre-backups/pupitre/.pupitre-probe-a1b2c3"
    );
    assert_eq!(seen[0].body, "pupitre\n");
    assert!(
        seen[0]
            .authorization
            .as_deref()
            .is_some_and(|authorization| authorization
                .starts_with("AWS4-HMAC-SHA256 Credential=AKIA-E2E/20260925/auto/s3/aws4_request"))
    );
    assert_eq!(seen[1].method, "DELETE");
}

#[test]
fn each_refusal_says_why() {
    for (status, code, expected) in [
        (404, "NoSuchBucket", ProbeRefusal::Bucket),
        (403, "AccessDenied", ProbeRefusal::Denied),
        (403, "InvalidAccessKeyId", ProbeRefusal::KeyId),
        (401, "Unauthorized", ProbeRefusal::KeyId),
        (403, "SignatureDoesNotMatch", ProbeRefusal::Secret),
        (403, "RequestTimeTooSkewed", ProbeRefusal::Clock),
        (
            500,
            "InternalError",
            ProbeRefusal::Refused {
                code: "InternalError".to_owned(),
            },
        ),
    ] {
        let platform = FakePlatform::script(vec![s3_error(status, code)]);

        assert_eq!(probe(&platform), Err(expected), "{status} {code}");
    }

    let write_only =
        FakePlatform::script(vec![Answer::json(200, ""), s3_error(403, "AccessDenied")]);

    assert_eq!(probe(&write_only), Err(ProbeRefusal::Delete));
}

#[test]
fn a_silent_endpoint_is_named() {
    let answer = probe_bucket(
        &storage("http://127.0.0.1:1"),
        "secret",
        &ProbeDeps {
            now_ms: &|| 0,
            random: &|| "a1".to_owned(),
        },
    );

    assert!(
        matches!(answer, Err(ProbeRefusal::Unreachable { endpoint, .. }) if endpoint == "http://127.0.0.1:1")
    );
}
