use std::io;

use contract::{BACKUP_TRIGGER_SCHEDULE, BackupManifest, BackupRunResult, validate_value};

use super::*;
use crate::register_commands;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl io::Write for Captured {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);

        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn session(b: &Bench, requests: &[&str]) -> Vec<Value> {
    let mut server = protocol::Server::new(protocol::Options { agent_version: "0.8.0-test".into(), ..protocol::Options::default() });
    register_commands(&mut server, b.service.clone());

    let hello = format!(r#"{{"id":1,"cmd":"hello","params":{{"app_version":"0.8.0","protocol":{}}}}}"#, contract::protocol_version());
    let input = format!("{hello}\n{}\n", requests.join("\n"));

    let out = Captured::default();
    server.serve(Cursor::new(input.into_bytes()), out.clone()).unwrap();

    let written = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();

    written.trim().split('\n').map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn answer(lines: &[Value], id: i64) -> &Value {
    lines.iter().find(|line| line["id"] == id && line.get("event").is_none()).unwrap_or_else(|| panic!("no answer to {id}: {lines:?}"))
}

#[test]
fn the_commands_read_their_secrets_on_the_line_after_the_request() {
    let (bucket, source, made) = backed_up();
    let location = serde_json::to_string(&source.location()).unwrap();
    let secrets = serde_json::to_string(&source.secrets()).unwrap();

    let inspect = |id: i64| format!(r#"{{"id":{id},"cmd":"backup.inspect","params":{{"location":{location},"secrets_stdin":true}}}}"#);
    let lines = session(
        &Bench::new(&bucket),
        &[
            &inspect(2),
            &secrets,
            &inspect(3),
            r#"{"access_key_id":"only half"}"#,
            r#"{"id":4,"cmd":"backup.status","params":{}}"#,
            r#"{"id":5,"cmd":"backup.restore.abort","params":{}}"#,
        ],
    );

    let inspected = answer(&lines, 2);
    let manifest: BackupManifest = serde_json::from_value(inspected["result"].clone()).unwrap();
    assert!(inspected["ok"] == true && manifest.id == made.id, "{inspected}");

    let refused = answer(&lines, 3);
    assert!(refused["ok"] == false && refused["error"]["code"] == "bad_request" && refused["error"]["fix"] != "", "{refused}");

    assert_eq!(answer(&lines, 4)["ok"], true);

    let aborted = answer(&lines, 5);
    assert!(aborted["ok"] == true && aborted["result"] == json!({"done": true}), "{aborted}");
}

#[test]
fn a_backup_from_the_protocol_streams_its_steps() {
    let b = Bench::new(&fresh_bucket()).configured();

    let lines = session(&b, &[r#"{"id":2,"cmd":"backup.run","params":{"projects":"none"}}"#]);

    let steps: Vec<String> = lines
        .iter()
        .filter(|line| line["event"] == "step" && line["id"] == 2)
        .map(|line| line["step"].as_str().unwrap().to_string())
        .collect();
    let joined = steps.join(" ");

    for want in ["setup", "home", "db:postgres:*", "db:postgres:shop", "db:redis:*", "path:notes", "manifest", "declare", "prune"] {
        assert!(joined.contains(want), "steps {steps:?} lack {want}");
    }

    assert!(!joined.contains("project:"), "projects none carries no project");

    let ran = answer(&lines, 2);
    let result: BackupRunResult = serde_json::from_value(ran["result"].clone()).unwrap();
    assert!(ran["ok"] == true && result.declared, "{ran}");
    validate_value("BackupRunResult", &result).unwrap();
}

#[test]
fn a_manual_backup_carries_the_name_given_to_it_to_the_manifest_and_the_platform() {
    let b = Bench::new(&fresh_bucket()).configured();

    let lines = session(
        &b,
        &[
            r#"{"id":2,"cmd":"backup.run","params":{"name":"Avant la migration 🙂"}}"#,
            r#"{"id":3,"cmd":"backup.run","params":{"name":" avant "}}"#,
            &format!(r#"{{"id":4,"cmd":"backup.run","params":{{"name":"{}"}}}}"#, "é".repeat(81)),
        ],
    );

    assert_eq!(answer(&lines, 2)["ok"], true, "{:?}", answer(&lines, 2));

    let declared = b.platform.declarations();
    assert!(declared.len() == 1 && declared[0].name == "Avant la migration 🙂", "{declared:?}");
    validate_value("BackupDeclaration", &declared[0]).unwrap();

    for id in [3, 4] {
        let refused = answer(&lines, id);
        assert!(refused["ok"] == false && refused["error"]["code"] == "bad_request", "{refused}");
    }
}

#[test]
fn a_scheduled_backup_has_no_name() {
    let b = Bench::new(&fresh_bucket()).configured();

    b.run(BACKUP_TRIGGER_SCHEDULE);

    let encoded = gocompat::json::marshal_string(&b.platform.declarations()[0]);
    assert!(!encoded.contains(r#""name""#), "{encoded}");
}

#[test]
fn a_name_counts_its_length_as_the_platform_does() {
    assert!(crate::nameable("Avant la migration 🙂"));
    assert!(!crate::nameable(" avant "));
    assert!(!crate::nameable(&"é".repeat(81)));
}
