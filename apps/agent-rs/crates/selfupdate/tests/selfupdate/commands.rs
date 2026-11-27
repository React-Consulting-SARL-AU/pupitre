use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use contract::{ErrorCode, License};
use gocompat::json::Value;

use crate::support::*;

#[derive(Clone, Default)]
struct Output(Arc<Mutex<Vec<u8>>>);

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);

        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn serve(bench: &Bench, granted: License, requests: &[String]) -> Vec<Value> {
    let mut server = protocol::Server::new(protocol::Options {
        agent_version: CURRENT_AGENT.into(),
        license: Some(license::fixed(granted)),
        ..protocol::Options::default()
    });
    selfupdate::register_commands(&mut server, bench.options.clone());

    let out = Output::default();
    let input = format!("{}\n", requests.join("\n"));
    i18n::isolated(|| server.serve(io::Cursor::new(input.into_bytes()), out.clone())).unwrap();

    let written = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();

    written
        .trim()
        .split('\n')
        .map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("unreadable answer {line:?}: {error}")))
        .collect()
}

const HELLO: &str = r#"{"id":1,"cmd":"hello","params":{"app_version":"1.0.0","protocol":3}}"#;

fn upgrade(params: &str) -> String {
    format!(r#"{{"id":2,"cmd":"agent.upgrade","params":{params}}}"#)
}

#[test]
fn agent_upgrade_answers_in_restricted_mode() {
    let bench = Bench::new();
    bench.platform().state_status = 401;

    let answers = serve(&bench, License::Restricted, &[HELLO.into(), upgrade(&format!(r#"{{"version":"{NEXT_AGENT}"}}"#))]);

    assert_eq!((answers.len(), &answers[1]["ok"]), (2, &Value::Bool(true)), "{answers:?}");
    contract::validate("AgentUpgradeResult", &answers[1]["result"]).expect("the result is the contract's");
    assert_eq!(bench.binary(), NEW_BINARY);
}

#[test]
fn agent_upgrade_is_announced_among_the_capabilities() {
    let bench = Bench::new();

    let answers = serve(&bench, License::Restricted, &[HELLO.into()]);

    assert!(answers[0]["result"]["capabilities"].as_array().unwrap().iter().any(|capability| capability == "agent.upgrade"), "{answers:?}");
}

#[test]
fn agent_upgrade_refuses_a_downgrade_through_the_protocol() {
    let bench = Bench::new();

    let answers = serve(&bench, License::Valid, &[HELLO.into(), upgrade(&format!(r#"{{"version":"{OLDER_AGENT}"}}"#))]);

    assert_eq!(
        (&answers[1]["ok"], &answers[1]["error"]["code"]),
        (&Value::Bool(false), &Value::from(ErrorCode::DowngradeRefused.as_str()))
    );
    assert_eq!(bench.binary(), OLD_BINARY);
}

#[test]
fn agent_upgrade_installs_an_older_version_on_the_owners_word() {
    let bench = Bench::new();

    let answers =
        serve(&bench, License::Valid, &[HELLO.into(), upgrade(&format!(r#"{{"version":"{OLDER_AGENT}","allow_downgrade":true}}"#))]);

    assert_eq!(answers[1]["ok"], true, "{answers:?}");
    assert_eq!(bench.binary(), NEW_BINARY);
}

#[test]
fn agent_upgrade_surfaces_bad_signature_through_the_protocol() {
    let bench = Bench::new();
    bench.platform().signed_version = NEXT_AGENT.into();

    let answers = serve(&bench, License::Restricted, &[HELLO.into(), upgrade(r#"{"version":"2.0.0"}"#)]);

    assert_eq!((&answers[1]["ok"], &answers[1]["error"]["code"]), (&Value::Bool(false), &Value::from("bad_signature")));
    assert!(answers[1]["error"]["fix"].as_str().is_some_and(|fix| !fix.is_empty()), "a signature refusal must carry a fix");
}
