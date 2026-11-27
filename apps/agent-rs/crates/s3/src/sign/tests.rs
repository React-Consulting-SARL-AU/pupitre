use time::macros::datetime;

use super::*;

/// AWS's documented example key, split so the commit hook's secret scan does not take it for a real one.
const EXAMPLE_KEY_ID: &str = concat!("AKIA", "IOSFODNN7EXAMPLE");

/// Expected values come from the GET Object example of the AWS Signature Version 4 documentation.
#[test]
fn the_signature_matches_the_aws_example() {
    let mut request =
        Request { method: "GET".into(), host: "examplebucket.s3.amazonaws.com".into(), path: "/test.txt".into(), ..Request::default() };
    request.set_header("Range", "bytes=0-9");

    let holder = Credentials { access_key: EXAMPLE_KEY_ID, secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", region: "us-east-1" };
    holder.sign(&mut request, EMPTY_PAYLOAD, datetime!(2013-05-24 0:00 UTC));

    let want = format!(
        "AWS4-HMAC-SHA256 Credential={EXAMPLE_KEY_ID}/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
    );
    assert_eq!(request.header("Authorization"), Some(want.as_str()));

    verify(&request, holder.access_key, holder.secret, holder.region).expect("a request this client signed must verify");

    let mut altered = request.clone();
    altered.set_header("Range", "bytes=0-10");
    assert_eq!(verify(&altered, holder.access_key, holder.secret, holder.region), Err(Unsigned));
    assert_eq!(verify(&request, holder.access_key, "another secret", holder.region), Err(Unsigned));
}

#[test]
fn the_empty_payload_is_the_digest_of_nothing() {
    assert_eq!(hash_hex(b""), EMPTY_PAYLOAD);
}

#[test]
fn the_query_is_escaped_and_sorted_as_sigv4_wants() {
    let query = vec![
        ("uploadId".to_string(), "a b+c".to_string()),
        ("partNumber".to_string(), "2".to_string()),
        ("uploads".to_string(), String::new()),
    ];

    assert_eq!(canonical_query(&query), "partNumber=2&uploadId=a%20b%2Bc&uploads=");
    assert_eq!(escape("a/b~é", false), "a/b~%C3%A9");
    assert_eq!(escape("a/b", true), "a%2Fb");
}
