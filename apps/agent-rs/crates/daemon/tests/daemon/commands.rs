use std::io::Write;
use std::sync::{Arc, Mutex};

use contract::License;
use daemon::{DEFAULT_KEYS_PATH, Options, register_commands};
use keys::Target;
use serde_json::{Value, json};
use sys::fake::SysContext;

use crate::devices::{SERVER_ID, asked, desktop, laptop, phone};
use crate::support::{Bench, HOST_KEY, LAPTOP, NOON, OWN};

const ENROLLMENT_TOKEN: &str = "enr-jeton-tres-secret";

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);

        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn spoken(options: Options, granted: license::Source, requests: &[String]) -> Vec<String> {
    let mut server = protocol::Server::new(protocol::Options {
        agent_version: "1.2.3".to_string(),
        license: Some(granted),
        ..protocol::Options::default()
    });
    register_commands(&mut server, options);

    let mut lines = vec![r#"{"id":1,"cmd":"hello","params":{"app_version":"1.2.3","protocol":3}}"#.to_string()];
    lines.extend_from_slice(requests);

    let out = Shared::default();
    server.serve(std::io::Cursor::new(format!("{}\n", lines.join("\n")).into_bytes()), out.clone()).unwrap();

    let written = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();

    written.trim().split('\n').map(str::to_string).collect()
}

fn session(b: &Bench, granted: license::Source, requests: &[String]) -> Vec<Value> {
    spoken(b.options(), granted, requests).iter().skip(1).map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn serve(b: &Bench, granted: License, requests: &[String]) -> Vec<Value> {
    session(b, license::fixed(granted), requests)
}

fn resolved(b: &Bench) -> license::Source {
    let resolver = b.resolver();

    Arc::new(move || resolver.state())
}

fn serve_resolved(b: &Bench, requests: &[String]) -> Vec<Value> {
    session(b, resolved(b), requests)
}

fn request(id: i64, cmd: &str, params: Value) -> String {
    json!({"id": id, "cmd": cmd, "params": params}).to_string()
}

fn code(answer: &Value) -> &str {
    answer["error"]["code"].as_str().unwrap_or_default()
}

fn assert_keys_result(answer: &Value, fingerprints: usize) {
    assert_eq!(answer["ok"], true, "refused: {answer}");

    let result = &answer["result"];
    contract::validate("KeysListResult", &contract::decode(result.to_string().as_bytes()).unwrap())
        .unwrap_or_else(|error| panic!("result outside the contract: {error}"));

    let keys = result["keys"].as_array().unwrap();
    assert_eq!(keys.len(), fingerprints, "{result}");

    for key in keys {
        assert!(key["fingerprint"].as_str().unwrap().starts_with("SHA256:"), "fingerprint = {key}");
    }
}

fn enroll_requests(b: &Bench) -> Vec<String> {
    vec![
        request(2, "enroll", json!({"platform_url": b.platform.url, "secrets_stdin": true})),
        json!({"enrollment_token": ENROLLMENT_TOKEN}).to_string(),
    ]
}

#[test]
fn keys_sync_then_keys_list_answer_the_contract() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);
    b.platform.want(vec![
        asked(&laptop(), vec![]),
        asked(&desktop(), vec![laptop().approves(&desktop(), b.now())]),
        asked(&phone(), vec![]),
    ]);

    let answers = serve(&b, License::Valid, &[request(2, "keys.sync", json!({})), request(3, "keys.list", json!({}))]);

    assert_keys_result(&answers[0], 2);
    assert_keys_result(&answers[1], 2);

    let listed = &answers[1]["result"];
    assert_eq!(listed["synced_at"], gocompat::time::rfc3339(NOON));
    assert_eq!(listed["pending"], json!([phone().fingerprint()]));

    for key in listed["keys"].as_array().unwrap() {
        assert_eq!(key["signer"], true, "every key the agent kept is a signer: {listed}");
    }
}

#[test]
fn keys_list_says_which_keys_sign() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);
    keys::sync(
        &SysContext::new(&b.fake),
        &Target { path: keys::DEFAULT_PATH.to_string(), owner: String::new() },
        &[laptop().key(), desktop().key()],
    )
    .unwrap();

    let answer = &serve(&b, License::Valid, &[request(2, "keys.list", json!({}))])[0];
    assert_keys_result(answer, 2);

    let listed = &answer["result"];
    for key in listed["keys"].as_array().unwrap() {
        assert_eq!(key["signer"] == true, key["fingerprint"] == laptop().fingerprint().as_str(), "{listed}");
    }

    assert!(listed.get("pending").is_none(), "no state was read, nothing is pending: {listed}");
}

#[test]
fn keys_trust_lays_the_device_key() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);

    let trusted = request(2, "keys.trust", json!({"public_key": desktop().line}));
    let answers = serve(&b, License::Valid, &[trusted.clone(), trusted.replace(r#""id":2"#, r#""id":3"#)]);

    assert_keys_result(&answers[0], 2);
    assert_keys_result(&answers[1], 2);

    contract::validate("KeysTrustResult", &contract::decode(answers[0]["result"].to_string().as_bytes()).unwrap()).unwrap();

    let trust = b.trust();
    assert!(
        trust.trusts(&desktop().fingerprint()) && trust.signers.len() == 2 && trust.signers[1].via == keys::VIA_ONBOARDING,
        "trust = {trust:?}"
    );

    assert!(b.opens(&desktop()) && b.opens(&laptop()) && b.authorized().contains(OWN), "authorized_keys:\n{}", b.authorized());
    assert_eq!(b.fake.lock().modes.get(keys::DEFAULT_SIGNERS_PATH), Some(&0o600));
}

#[test]
fn keys_trust_on_a_fresh_server_waits_for_dev_then_lays_the_key() {
    let b = Bench::new(true);
    b.fake.lock().files.remove(DEFAULT_KEYS_PATH);

    let answer = &serve(&b, License::Valid, &[request(2, "keys.trust", json!({"public_key": desktop().line}))])[0];
    assert_keys_result(answer, 0);

    assert!(b.trust().trusts(&desktop().fingerprint()), "the device was not trusted");
    assert!(b.file(DEFAULT_KEYS_PATH).is_none(), "authorized_keys was written before dev exists");

    b.platform.want(vec![asked(&desktop(), vec![])]);
    b.sync(&b.agent());
    assert!(b.file(DEFAULT_KEYS_PATH).is_none(), "a sync wrote authorized_keys before dev exists");

    b.fake.lock().dirs.insert("/home/dev/.ssh".to_string());
    b.sync(&b.agent());

    assert!(b.opens(&desktop()), "authorized_keys once dev exists:\n{}", b.authorized());
}

#[test]
fn keys_trust_clears_an_earlier_removal() {
    let b = Bench::new(true);
    b.trusting(&[&laptop(), &desktop()]);
    b.platform.want(vec![asked(&laptop(), vec![])]);
    b.sync(&b.agent());

    assert!(b.trust().removed_at(&desktop().fingerprint()).is_some(), "no removal to clear");

    let answer = &serve(&b, License::Valid, &[request(2, "keys.trust", json!({"public_key": desktop().line}))])[0];
    assert_keys_result(answer, 2);

    assert!(b.trust().removed_at(&desktop().fingerprint()).is_none(), "the removal outlives the gesture");
}

#[test]
fn keys_trust_refuses_what_cannot_sign() {
    let b = Bench::new(true);
    let ecdsa_body = "AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBNH5F8J50Xgsj+WzK4rJlQktX5PrBNTPY3qWAXqzpfdCVu0jyBMPMYXiiNXEKaKpAhcqV3CKKAS1HTNag6sqX9s=";

    for key in [
        format!("ssh-ed25519 {ecdsa_body}"),
        "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC7".to_string(),
        format!("{} jordan@desktop", desktop().line),
        format!(r#"command="true" {}"#, desktop().line),
    ] {
        let answer = &serve(&b, License::Valid, &[request(2, "keys.trust", json!({"public_key": key}))])[0];
        assert!(answer["ok"] == false && code(answer) == "bad_request", "{key}: {answer}");
    }

    assert!(b.file(keys::DEFAULT_SIGNERS_PATH).is_none() && !b.opens(&desktop()), "a refused key was laid");
}

#[test]
fn keys_trust_needs_a_root_serve() {
    let b = Bench::new(true);
    let options = Options { euid: Some(Arc::new(|| 1000)), ..b.options() };

    let mut server =
        protocol::Server::new(protocol::Options { license: Some(license::fixed(License::Valid)), ..protocol::Options::default() });
    register_commands(&mut server, options);

    let refusal = server.call("keys.trust", &gocompat::json::to_value(&json!({"public_key": desktop().line})), None).unwrap_err();
    assert!(
        refusal.code == contract::ErrorCode::BadRequest && refusal.fix.contains("sudo pupitred serve --privileged"),
        "err = {refusal:?}"
    );

    assert!(!b.opens(&desktop()), "a key was laid by a serve that is not root");
}

#[test]
fn keys_list_answers_an_empty_block() {
    let b = Bench::new(true);

    assert_keys_result(&serve(&b, License::Valid, &[request(2, "keys.list", json!({}))])[0], 0);
}

#[test]
fn keys_sync_says_when_the_platform_refuses_the_token() {
    let b = Bench::new(true);
    b.platform.suspend(401);

    let answer = &serve(&b, License::Valid, &[request(2, "keys.sync", json!({}))])[0];
    assert!(answer["ok"] == false && code(answer) == "license_required", "{answer}");

    let fix = answer["error"]["fix"].as_str().unwrap();
    assert!(fix.contains(&b.platform.url), "the fix must send the client to the platform that refused, {}: {fix}", b.platform.url);
}

#[test]
fn keys_sync_says_when_the_server_is_not_enrolled() {
    let b = Bench::new(false);

    let answer = &serve(&b, License::Valid, &[request(2, "keys.sync", json!({}))])[0];
    assert!(answer["ok"] == false && code(answer) == "bad_request", "{answer}");
}

#[test]
fn the_keys_commands_close_in_restricted_mode() {
    let b = Bench::new(true);

    for answer in serve(&b, License::Restricted, &[request(2, "keys.sync", json!({})), request(3, "keys.list", json!({}))]) {
        assert!(answer["ok"] == false && code(&answer) == "license_required", "{answer}");
    }
}

#[test]
fn enroll_trades_the_token_taken_from_the_secret_line() {
    let b = Bench::new(false);
    b.platform.want(vec![]);

    let answers = serve_resolved(&b, &enroll_requests(&b));
    assert_eq!(answers.len(), 1);

    let answer = &answers[0];
    assert_eq!(answer["ok"], true, "refused: {answer}");

    let result = &answer["result"];
    contract::validate("EnrollResult", &contract::decode(result.to_string().as_bytes()).unwrap()).unwrap();

    let resolved = b.resolver().current();
    assert!(
        result["enrolled"] == true
            && result["license"] == resolved.as_str()
            && result["synced_at"].as_str().is_some_and(|at| !at.is_empty()),
        "result = {result}, the machine now resolves {}",
        resolved.as_str()
    );

    assert_eq!(b.recorded(), License::Valid, "the first state read must be written down valid");

    let traded = b.platform.traded();
    assert!(traded.len() == 1 && traded[0].token == ENROLLMENT_TOKEN, "{traded:?}");
    assert!(traded[0].host_public_key == HOST_KEY && traded[0].arch == "amd64", "{traded:?}");

    assert_eq!(platform::load_token(&b.fake, platform::DEFAULT_TOKEN_PATH).unwrap(), "jeton-de-serveur");
    assert_eq!(platform::load_server_id(&b.fake, ""), SERVER_ID, "the first state was not read");
}

#[test]
fn enroll_never_writes_the_token_down_anywhere() {
    let b = Bench::new(false);

    for line in spoken(b.options(), resolved(&b), &enroll_requests(&b)) {
        assert!(!line.contains(ENROLLMENT_TOKEN), "the token leaves the agent: {line}");
    }

    assert!(!b.journal().contains(ENROLLMENT_TOKEN), "the token is in the journal:\n{}", b.journal());
    assert!(b.journal().contains("server enrolled"), "the enrolment is not journalled:\n{}", b.journal());
}

#[test]
fn a_refusal_that_carries_the_token_is_redacted() {
    let b = Bench::new(false);
    b.platform.lock().echo = true;

    let answer = &serve_resolved(&b, &enroll_requests(&b))[0];
    assert_eq!(answer["ok"], false, "a refused token enrolled the server");
    assert_eq!(code(answer), "license_required", "{answer}");

    let message = answer["error"]["message"].as_str().unwrap();
    assert!(!message.contains(ENROLLMENT_TOKEN), "the token is in the refusal: {message}");
    assert!(message.contains("[secret]"), "the refusal masks nothing: {message}");

    assert!(!platform::enrolled(&b.fake, platform::DEFAULT_TOKEN_PATH), "a refused exchange wrote a server token");
}

#[test]
fn a_restricted_server_enrols_again_without_the_console() {
    let b = Bench::new(true);
    b.platform.allow(&[LAPTOP]);
    b.fake.lock().files.insert(platform::DEFAULT_TOKEN_PATH.to_string(), b"jeton-revoque\n".to_vec());

    let mut requests = enroll_requests(&b);
    requests.push(request(3, "keys.sync", json!({})));

    let answers = serve(&b, License::Restricted, &requests);
    assert_eq!(answers.len(), 2);

    assert_eq!(answers[0]["ok"], true, "a restricted server cannot re-enrol: {}", answers[0]);
    contract::validate("EnrollResult", &contract::decode(answers[0]["result"].to_string().as_bytes()).unwrap()).unwrap();

    assert_eq!(platform::load_token(&b.fake, platform::DEFAULT_TOKEN_PATH).unwrap(), "jeton-de-serveur");

    assert!(answers[1]["ok"] == false && code(&answers[1]) == "license_required", "restricted mode opens beyond enroll: {}", answers[1]);
}

/// The release build's unenrolled state is named explicitly: a dev build resolves its own whatever the disk holds.
#[test]
fn only_enroll_opens_on_a_binary_without_a_server_token() {
    let b = Bench::new(false);
    let unenrolled: license::Source = Arc::new(|| license::State { license: License::Restricted, enrolled: false });

    let refused = &session(&b, unenrolled.clone(), &[request(2, "keys.sync", json!({}))])[0];
    assert!(refused["ok"] == false && code(refused) == "license_required", "keys.sync = {refused}");

    let answer = &session(&b, unenrolled, &enroll_requests(&b))[0];
    assert_eq!(answer["ok"], true, "enroll refused on an unenrolled binary: {answer}");
}

#[test]
fn enroll_refuses_a_secret_line_that_is_not_one() {
    for line in [r#"{"platform_url":"https://app.pupitre.studio/api/v1"}"#, r#"{"enrollment_token":""}"#] {
        let b = Bench::new(false);

        let requests = [request(2, "enroll", json!({"platform_url": b.platform.url, "secrets_stdin": true})), line.to_string()];
        let answer = &serve_resolved(&b, &requests)[0];

        assert!(
            answer["ok"] == false && code(answer) == "bad_request" && answer["error"]["fix"].as_str().is_some_and(|fix| !fix.is_empty()),
            "line {line}: {answer}"
        );

        assert!(b.platform.traded().is_empty(), "line {line}: an exchange took place");
    }
}

#[test]
fn platform_sync_reads_the_state_and_beats_at_once() {
    let b = Bench::new(true);
    b.platform.allow(&[LAPTOP]);

    let answer = &serve(&b, License::Valid, &[request(2, "platform.sync", json!({}))])[0];
    assert_eq!(answer["ok"], true, "{answer}");

    let synced = &answer["result"];
    assert!(
        synced["synced_at"] == gocompat::time::rfc3339(NOON).as_str() && synced["heartbeat_at"].as_str().is_some_and(|at| !at.is_empty()),
        "{synced}"
    );

    assert_eq!(b.platform.heartbeats().len(), 1, "one heartbeat");
}

#[test]
fn platform_sync_stays_open_in_restricted_mode() {
    let b = Bench::new(true);
    b.platform.allow(&[LAPTOP]);

    let answer = &serve(&b, License::Restricted, &[request(2, "platform.sync", json!({}))])[0];
    assert_eq!(answer["ok"], true, "{answer}");
}

#[test]
fn platform_sync_says_when_the_server_is_not_enrolled() {
    let b = Bench::new(false);

    let answer = &serve(&b, License::Valid, &[request(2, "platform.sync", json!({}))])[0];
    assert!(
        answer["ok"] == false && code(answer) == "bad_request" && answer["error"]["fix"].as_str().is_some_and(|fix| !fix.is_empty()),
        "{answer}"
    );
}
