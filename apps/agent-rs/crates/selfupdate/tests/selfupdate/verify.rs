use std::cmp::Ordering;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use selfupdate::{
    KeyError, compare_versions, decode_signature, embedded_public_key, fingerprint, older, parse_public_key, signed_message, verify,
};

use crate::support::*;

#[test]
fn signed_message_has_the_form_the_pipeline_signs() {
    let message = signed_message("1.4.2", "amd64", &"ab".repeat(32));

    assert_eq!(String::from_utf8(message).unwrap(), format!("pupitred\n1.4.2\namd64\n{}\n", "ab".repeat(32)));
}

#[test]
fn fingerprint_is_the_hex_sha256() {
    assert_eq!(fingerprint(b"pupitred"), "a560bda2eb56f0090414c7528d83a19972fbe26b3c768144c8e99a242ffdf162");
}

#[test]
fn decode_signature_refuses_what_is_not_an_ed25519_signature() {
    for encoded in ["".to_string(), "not base64!".to_string(), STANDARD.encode("trop court")] {
        assert!(decode_signature(&encoded).is_err(), "signature accepted: {encoded:?}");
    }
}

#[test]
fn decode_signature_accepts_the_encoding_the_platform_stores() {
    let private = pair(3);
    let encoded = sign(&private, "1.0.0", "arm64", "ab");
    assert_eq!(encoded.len(), 88, "the stored signature is 88 characters long");

    let signature = decode_signature(&encoded).unwrap();
    assert!(verify(&private.pk, "1.0.0", "arm64", "ab", &signature), "the signature was not recognized");

    let unpadded = decode_signature(encoded.trim_end_matches('=')).unwrap();
    assert_eq!(unpadded, signature, "the unpadded form Go's fallback reads");
}

#[test]
fn parse_public_key_refuses_anything_but_an_ed25519_key() {
    assert_eq!(parse_public_key(""), Err(KeyError::Absent));

    for encoded in ["not base64!".to_string(), STANDARD.encode("trop court")] {
        assert_eq!(parse_public_key(&encoded), Err(KeyError::Unreadable), "key accepted: {encoded:?}");
    }
}

#[test]
fn embedded_public_key_is_absent_until_the_release_build_sets_it() {
    assert_eq!(embedded_public_key(), Err(KeyError::Absent), "a key is embedded in the test build");
}

#[test]
fn compare_versions_orders_semver() {
    let cases = [
        ("1.0.0", "1.0.0", Ordering::Equal),
        ("1.0.1", "1.0.0", Ordering::Greater),
        ("1.1.0", "1.0.9", Ordering::Greater),
        ("2.0.0", "10.0.0", Ordering::Less),
        ("0.9.0", "1.0.0", Ordering::Less),
        ("1.0.0-beta.1", "1.0.0", Ordering::Less),
        ("1.0.0-beta.2", "1.0.0-beta.10", Ordering::Less),
        ("1.0.0-beta", "1.0.0-alpha", Ordering::Greater),
        ("1.0.0+build.7", "1.0.0", Ordering::Equal),
    ];

    for (left, right, expected) in cases {
        assert_eq!(compare_versions(left, right), expected, "{left} vs {right}");
        assert_eq!(compare_versions(right, left), expected.reverse(), "{right} vs {left}");
    }
}

#[test]
fn compare_versions_falls_back_on_the_string_order() {
    assert_eq!(compare_versions("nightly", "nightly"), Ordering::Equal, "two identical non-semver versions compare equal");
    assert!(older("1.0.0", "nightly") && older("1.4.0", "dev"), "the fallback order must stay total");
    assert!(!older("nightly", "1.0.0"), "the fallback order must stay antisymmetric");
}

#[test]
fn older_names_the_strict_order() {
    assert!(older("0.9.0", "1.0.0"));
    assert!(!older("1.0.0", "1.0.0"), "a version does not come before itself");
}
