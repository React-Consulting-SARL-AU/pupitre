use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use contract::{BackupBeat, KeysBeat};
use gocompat::context::Context;
use gocompat::json::Value;
use platform::{Client, Enrollment, Heartbeat, State};
use serde::Serialize;

use crate::support::{Reply, serve};

const SAMPLE_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINIqIikYhGRpaqoJuvKifjn/NLVieWICV3MrBVyZO2Lj";

fn full_heartbeat() -> Heartbeat {
    Heartbeat {
        disk: 41.0,
        ram: 62.0,
        load: 0.4,
        sessions: vec!["web/claude".into()],
        stack_version: "1.2.3".into(),
        modules: vec!["core.system".into()],
        agent_version: "1.2.3".into(),
        ssh_user: "dev".into(),
        disk_total_gb: 556.0,
        disk_free_gb: 1.8,
        ram_total_mb: 4096.0,
        ram_used_mb: 2048.0,
        backup: Some(BackupBeat {
            interval_hours: 24,
            last_run_at: "2026-09-19T03:15:00Z".into(),
            last_ok_at: "2026-09-19T03:15:00Z".into(),
            ..BackupBeat::default()
        }),
        keys: Some(KeysBeat { signers: Some(Vec::new()), pending: Some(Vec::new()) }),
    }
}

fn full_enrollment() -> Enrollment {
    Enrollment {
        token: "jeton-d-enrolement".into(),
        host_public_key: "ssh-ed25519 AAAA root@vps".into(),
        agent_version: "1.2.3".into(),
        arch: "amd64".into(),
    }
}

#[test]
fn every_call_sends_what_the_contract_declares() {
    let sent = Arc::new(Mutex::new(BTreeMap::new()));
    let keep = sent.clone();
    let server = serve(move |request| {
        keep.lock().unwrap().insert(request.path.clone(), request.body.clone());

        if request.path == "/agent/exchange" {
            return Reply::ok(r#"{"server_token":"jeton-de-serveur"}"#);
        }

        Reply::status(204)
    });

    let client = Client { base_url: server.url.clone(), token: "jeton".into(), ..Client::default() };
    let ctx = Context::background();

    client.exchange(&ctx, &full_enrollment()).unwrap();
    client.beat(&ctx, &full_heartbeat()).unwrap();
    client.beat(&ctx, &Heartbeat::default()).unwrap();

    let sent = sent.lock().unwrap();
    for (path, definition) in [("/agent/exchange", "AgentExchange"), ("/agent/heartbeat", "Heartbeat")] {
        let decoded = contract::decode(&sent[path]).unwrap();

        contract::validate(definition, &decoded).unwrap_or_else(|error| panic!("{definition}: {error}"));
    }
}

fn properties_of(definition: &str) -> Vec<String> {
    let schema = contract::definition(definition).unwrap_or_else(|| panic!("{definition} is not in the contract"));

    schema["properties"].as_object().map(|properties| properties.keys().cloned().collect()).unwrap_or_default()
}

fn fields_of<T: Serialize>(value: &T) -> Vec<String> {
    let encoded: Value = gocompat::json::unmarshal(&gocompat::json::marshal(value)).unwrap();

    encoded.as_object().map(|fields| fields.keys().cloned().collect()).unwrap_or_default()
}

#[test]
fn no_field_of_a_payload_is_unknown_to_the_contract() {
    for (definition, fields) in [
        ("AgentExchange", fields_of(&full_enrollment())),
        ("Heartbeat", fields_of(&full_heartbeat())),
        ("AgentState", fields_of(&State::default())),
    ] {
        let declared = properties_of(definition);

        for field in fields {
            assert!(declared.contains(&field), "{definition}: {field} is not in the contract");
        }
    }
}

#[test]
fn the_state_of_the_contract_is_read_whole() {
    let answer = format!(
        r#"{{"license":"grace","entitlement":"grace","valid_until":"2026-09-05T12:00:00.000Z","authorized_keys":[],"keys":[{{"public_key":"{SAMPLE_KEY}","user_id":"u1","device_id":"d1","approvals":[]}}],"target_version":"1.4.0","minimum_version":"1.2.0","hostname":"vps","server_id":"cm0k2x9q80000a1b2c3d4e5f6"}}"#
    );

    let decoded = contract::decode(answer.as_bytes()).unwrap();
    contract::validate("AgentState", &decoded).unwrap_or_else(|error| panic!("the sample is not what the platform sends: {error}"));

    let server = serve(move |_| Reply::ok(&answer));
    let state = Client { base_url: server.url.clone(), token: "jeton".into(), ..Client::default() }.state(&Context::background()).unwrap();

    assert!(state.license == "grace" && state.minimum_version == "1.2.0" && state.server_id == "cm0k2x9q80000a1b2c3d4e5f6", "{state:?}");
    assert_eq!(state.keys.map(|keys| keys.len()), Some(1));
}

#[test]
fn the_default_platform_is_the_one_shared_names() {
    let path = golden::go_agent().join("internal/contract/platform.fixtures.json");
    let fixtures: Value = gocompat::json::unmarshal(&std::fs::read(&path).unwrap()).unwrap();

    let shared = fixtures["api_url"].as_str().unwrap_or_default();
    assert!(!shared.is_empty() && shared == platform::DEFAULT_BASE_URL, "agent {:?}, shared {shared:?}", platform::DEFAULT_BASE_URL);
}

#[test]
fn a_zero_state_marshals_as_go_marshals_it() {
    assert_eq!(
        gocompat::json::marshal_string(&State::default()),
        r#"{"license":"","valid_until":"0001-01-01T00:00:00Z","keys":null,"target_version":"","minimum_version":"","hostname":"","server_id":""}"#
    );
}
