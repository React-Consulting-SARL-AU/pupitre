use contract::License;
use selfupdate::VERSION;

use super::{Setup, decode_response, error_code};

/// The development build carries its own license, so hello answers dev whatever the disk says.
const BUILD_LICENSE: License = if cfg!(feature = "dev") { License::Dev } else { License::Valid };

#[test]
fn serve_negotiates_hello_then_answers_ping() {
    let setup = Setup::new();

    let lines = setup.serve_on(&[
        r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#,
        r#"{"id":2,"cmd":"ping"}"#,
        r#"{"id":3,"cmd":"snapshot"}"#,
    ]);
    assert_eq!(lines.len(), 3, "{lines:?}");

    let hello = decode_response(&lines[0]);
    assert_eq!(hello["ok"], true, "hello failed: {}", lines[0]);

    let result = &hello["result"];
    contract::validate("HelloResult", result).unwrap_or_else(|error| panic!("hello result violates HelloResult: {error}"));
    assert!(result["agent_version"] == VERSION && result["license"] == BUILD_LICENSE.as_str(), "unexpected hello result: {result}");

    let ping = decode_response(&lines[1]);
    assert!(ping["ok"] == true && ping["result"]["ts"].is_string(), "ping: {}", lines[1]);

    let snapshot = decode_response(&lines[2]);
    assert_eq!(snapshot["ok"], true, "snapshot failed: {}", lines[2]);
    contract::validate("SnapshotResult", &snapshot["result"])
        .unwrap_or_else(|error| panic!("snapshot result violates SnapshotResult: {error}"));
}

#[test]
fn serve_requires_hello() {
    let lines = Setup::new().serve_on(&[r#"{"id":1,"cmd":"ping"}"#]);

    assert_eq!(error_code(&lines[0]), "hello_required");
}

#[test]
fn serve_rejects_invalid_json_and_keeps_going() {
    let lines = Setup::new().serve_on(&["not json", r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#]);

    assert_eq!(error_code(&lines[0]), "bad_request");
    assert_eq!(decode_response(&lines[1])["ok"], true, "hello after a bad line failed: {}", lines[1]);
}
