//! Vectors printed by Go's crypto/ed25519 and encoding/json, the 2.7.0 agent's own libraries, on the same inputs.

use std::sync::{Arc, Mutex};

use selfupdate::{Identity, Request, decode_signature, fingerprint, parse_public_key, verify};

use crate::support::*;

/// ed25519.NewKeyFromSeed of 32 bytes of 7, as base64 of the 64-byte private key and of the public half.
const GO_PRIVATE: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwfqSmxj4pxSCr71UHsTLsX5lUd2rr6+e5JCHuppFEbSLA==";
const GO_PUBLIC: &str = "6kpsY+KcUgq+9VB7Ey7F+ZVHdq6+vnuSQh7qaRRG0iw=";
const GO_FINGERPRINT: &str = "665677ae12faef8f2fdd910dd804a2714db2e2fa04ed6c2b00114aaa5538512a";
/// ed25519.Sign over "pupitred\n2.7.0\namd64\n<fingerprint>\n".
const GO_SIGNATURE: &str = "ZWTndGh2SZqVCAgFQBr1pbpuKvULzzAvQOQlQW2x6lxw8OyGXMyhgrYpd9ss61JPJEPhgfmtkdQKTEjloxHpDw==";

#[test]
fn a_release_go_signed_verifies_here_and_this_build_signs_the_same_bytes() {
    let binary = b"pupitred, a release binary";
    assert_eq!(fingerprint(binary), GO_FINGERPRINT);

    let key = parse_public_key(GO_PUBLIC).unwrap();
    let signature = decode_signature(GO_SIGNATURE).unwrap();
    assert!(verify(&key, "2.7.0", "amd64", GO_FINGERPRINT, &signature));
    assert!(!verify(&key, "2.7.1", "amd64", GO_FINGERPRINT, &signature));

    let private = pair(7);
    assert_eq!(base64_of(private.sk.as_ref()), GO_PRIVATE, "the private key layout is Go's: seed then public half");
    assert_eq!(sign(&private, "2.7.0", "amd64", GO_FINGERPRINT), GO_SIGNATURE, "Ed25519 is deterministic: the same signature as Go's");
}

fn base64_of(bytes: &[u8]) -> String {
    use base64::Engine;

    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[test]
fn version_json_prints_what_a_go_predecessor_reads() {
    let identity = Identity { version: "2.7.0".into(), protocol: 3 };

    assert_eq!(gocompat::json::marshal_string(&identity), r#"{"version":"2.7.0","protocol":3}"#);
    assert_eq!(Identity::current().protocol, contract::protocol_version());
}

#[test]
fn the_new_binary_is_greeted_with_the_line_a_go_agent_writes() {
    let bench = Bench::new();
    let fed = Arc::new(Mutex::new(Vec::new()));
    let seen = fed.clone();

    bench.fake.lock().observe = Some(Arc::new(move |cmd| {
        if cmd.argv.join(" ") == format!("{BINARY} serve") {
            seen.lock().unwrap().push(String::from_utf8_lossy(&cmd.stdin).into_owned());
        }
    }));

    bench.upgrade_with(&Request { version: NEXT_AGENT.into(), ..Request::default() }).unwrap();

    assert_eq!(*fed.lock().unwrap(), ["{\"cmd\":\"hello\",\"id\":1,\"params\":{\"app_version\":\"1.1.0\",\"protocol\":3}}\n"]);
}
