use std::io::{self, Write};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use contract::{ConfigRevision, ConfigState, ErrorCode, License};
use golden::Transcript;
use serde_json::json;
use time::macros::datetime;

use super::*;

const TEST_AGENT_VERSION: &str = "0.0.0-test";

fn options(granted: License) -> Options {
    Options {
        agent_version: TEST_AGENT_VERSION.into(),
        license: Some(license::fixed(granted)),
        now: Arc::new(|| datetime!(2026-09-04 12:00 UTC)),
        ..Default::default()
    }
}

fn test_server(granted: License) -> Server {
    let mut server = Server::new(options(granted));

    server.register("probe", |_, _| -> Result<(), Error> {
        Err(Error::new(ErrorCode::Busy, "an installation is in progress").with_fix("Wait for the installation to finish."))
    });

    server.register("project.logs", |ctx, _| {
        ctx.emit("log", Fields::new().with("line", "vite v7 ready in 412 ms"));
        ctx.emit("log", Fields::new().with("line", "listening on :5173"));

        Ok(json!({"lines": 2}))
    });

    server.register("install", |ctx, _| {
        let secrets: serde_json::Map<String, Value> =
            gocompat::json::unmarshal(ctx.secrets.as_deref().unwrap_or_default().as_bytes()).map_err(Error::internal)?;
        let keys: Vec<&String> = secrets.keys().collect();

        Ok(json!({ "keys": keys }))
    });

    server.register("reboot", |_, _| -> Result<(), Error> { panic!("boom") });

    server.register("enroll", |ctx, _| {
        let secrets: Value = gocompat::json::unmarshal(ctx.secrets.as_deref().unwrap_or_default().as_bytes()).unwrap_or_default();
        if secrets["enrollment_token"].as_str().unwrap_or_default().is_empty() {
            return Err(Error::bad_request("enrolment token missing"));
        }

        Ok(json!({"enrolled": true, "license": "valid"}))
    });

    server
}

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);

        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Buffer {
    fn lines(&self) -> Vec<String> {
        let text = String::from_utf8(self.0.lock().unwrap().clone()).unwrap();

        text.trim_end_matches('\n').split('\n').filter(|line| !line.is_empty()).map(str::to_string).collect()
    }
}

/// Keeps `keep` writes, then fails every other as a broken pipe would.
struct Dropping {
    keep: usize,
    buffer: Buffer,
}

impl Write for Dropping {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.keep == 0 {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "write: broken pipe"));
        }

        self.keep -= 1;
        self.buffer.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn serve(server: &Server, input: &str) -> (io::Result<()>, Vec<String>) {
    let out = Buffer::default();
    let result = server.serve(io::Cursor::new(input.as_bytes().to_vec()), out.clone());

    (result, out.lines())
}

fn assert_contract_line(line: &str) {
    let value = contract::decode(line.as_bytes()).unwrap_or_else(|error| panic!("invalid JSON {line}: {error}"));
    let definition = if value.get("event").is_some() { "Event" } else { "Response" };

    contract::validate(definition, &value).unwrap_or_else(|error| panic!("output {line} violates {definition}: {error}"));
}

#[test]
fn the_go_transcripts_replay_byte_for_byte() {
    for path in golden::transcripts("internal/protocol/testdata") {
        let transcript = Transcript::read(&path);
        let granted = transcript.directive("license").and_then(License::parse).unwrap_or(License::Dev);

        let (result, got) = i18n::isolated(|| serve(&test_server(granted), &(transcript.input.join("\n") + "\n")));
        result.unwrap_or_else(|error| panic!("{}: serve: {error}", transcript.name()));

        for line in &got {
            assert_contract_line(line);
        }

        assert_eq!(got, transcript.expected, "{}", transcript.name());
    }
}

#[test]
fn hello_result_matches_the_contract() {
    let input = "{\"id\":1,\"cmd\":\"hello\",\"params\":{\"app_version\":\"0.2.0\",\"protocol\":3}}\n{\"id\":2,\"cmd\":\"ping\"}\n";
    let (_, lines) = serve(&test_server(License::Dev), input);

    for (line, definition) in lines.iter().zip(["HelloResult", "PingResult"]) {
        let value = contract::decode(line.as_bytes()).unwrap();
        contract::validate(definition, &value["result"]).unwrap();
    }
}

#[test]
fn hello_answers_a_direct_call_without_a_session() {
    let result = test_server(License::Dev).call("hello", &json!({"app_version": "0.2.0", "protocol": 3}), None).unwrap();

    contract::validate("HelloResult", &contract::decode(result.get().as_bytes()).unwrap()).unwrap();
}

#[test]
fn hello_names_the_server_once_the_platform_has() {
    let named = Arc::new(Mutex::new(String::new()));
    let source = named.clone();
    let server = Server::new(Options {
        agent_version: "1.0.0".into(),
        server_id: Some(Arc::new(move || source.lock().unwrap().clone())),
        ..Default::default()
    });
    let params = json!({"app_version": "1.0.0", "protocol": 3});

    assert!(!server.call("hello", &params, None).unwrap().get().contains("server_id"));

    *named.lock().unwrap() = "srv_42".into();

    assert!(server.call("hello", &params, None).unwrap().get().contains(r#""server_id":"srv_42""#));
}

#[test]
fn hello_refuses_an_app_below_the_agents_floor_on_the_same_protocol() {
    i18n::isolated(|| {
        let server = Server::new(Options { agent_version: "1.0.0".into(), ..Default::default() });

        let refused = server.call("hello", &json!({"app_version": "0.9.1", "protocol": 3, "locale": "en"}), None).unwrap_err();

        assert_eq!(refused.code, ErrorCode::ProtocolMismatch);
        assert!(refused.message.contains("0.9.1") && refused.fix.contains("1.0.0"), "{refused:?}");

        for app in ["1.0.0", "1.4.2", "1.0.0-rc.1", "dev"] {
            server.call("hello", &json!({"app_version": app, "protocol": 3}), None).unwrap();
        }
    });
}

#[test]
fn hello_still_answers_a_newer_agent_than_the_sheet_knows() {
    let server = Server::new(Options { agent_version: "0.9.1".into(), ..Default::default() });

    server.call("hello", &json!({"app_version": "1.0.0", "protocol": 3}), None).unwrap();
}

#[test]
fn an_id_that_does_not_grow_is_refused() {
    let input = [
        r#"{"id":7,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#,
        r#"{"id":7,"cmd":"ping"}"#,
        r#"{"id":3,"cmd":"ping"}"#,
        r#"{"id":8,"cmd":"ping"}"#,
    ]
    .join("\n")
        + "\n";

    let (_, lines) = i18n::isolated(|| serve(&test_server(License::Dev), &input));

    assert_eq!(lines.len(), 4);
    for line in &lines[1..3] {
        assert!(line.contains("\"bad_request\"") && line.contains("last id received 7"), "{line}");
    }
    assert!(lines[3].contains("\"ok\":true"));
}

#[test]
fn the_secret_line_reaches_the_handler_and_nothing_else() {
    let input = [
        r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#,
        r#"{"id":2,"cmd":"install","params":{"modules":["tool.github"],"config":{},"secrets_stdin":true}}"#,
        r#"{"API_KEY":"s3cret-de-test"}"#,
    ]
    .join("\n")
        + "\n";

    let (_, lines) = serve(&test_server(License::Dev), &input);
    let out = lines.join("\n");

    assert!(out.contains(r#""keys":["API_KEY"]"#), "{out}");
    assert!(!out.contains("s3cret-de-test"));
}

#[test]
fn serve_survives_invalid_input_and_returns_at_eof() {
    let mut input = b"\x00\xff\n\n   \n".to_vec();
    input.extend_from_slice(br#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#);

    let out = Buffer::default();
    test_server(License::Dev).serve(io::Cursor::new(input), out.clone()).unwrap();
    let lines = out.lines();

    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("\"bad_request\"") && lines[1].contains("\"ok\":true"));
}

#[test]
fn a_line_past_the_limit_is_refused_and_ends_the_session() {
    let input = format!(
        "{}\n{}\n",
        r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#,
        "a".repeat(serve::LINE_LIMIT + 1024)
    );

    let (result, lines) = i18n::isolated(|| serve(&test_server(License::Dev), &input));

    assert!(result.is_err(), "a flood must end the session, not pass as EOF");
    assert!(lines.join("\n").contains("four mebibytes"), "{lines:?}");
}

#[test]
fn the_largest_legal_line_still_passes() {
    let ping = r#"{"id":2,"cmd":"ping","params":{}}"#;
    let padded = format!("{ping}{}", " ".repeat(serve::LINE_LIMIT - ping.len() - 1));
    let input = format!("{}\n{padded}\n", r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#);

    let (result, lines) = serve(&test_server(License::Dev), &input);

    result.unwrap();
    assert!(lines.join("\n").contains(r#""ok":true,"result":{"ts""#));
}

#[test]
fn register_refuses_commands_outside_the_contract() {
    let unknown = std::panic::catch_unwind(|| test_server(License::Dev).register("nope", |_, _| Ok(())));
    let duplicate = std::panic::catch_unwind(|| test_server(License::Dev).register("ping", |_, _| Ok(())));

    assert!(unknown.is_err() && duplicate.is_err());
}

#[test]
fn capabilities_are_sorted() {
    assert_eq!(test_server(License::Dev).capabilities(), ["enroll", "hello", "install", "ping", "probe", "project.logs", "reboot"]);
}

#[test]
fn a_command_outlives_the_channel_that_carried_it() {
    let steps = Arc::new(Mutex::new(0));
    let counted = steps.clone();
    let mut server = Server::new(options(License::Dev));

    server.register("install", move |ctx, _| {
        for step in ["apt", "cluster", "role"] {
            ctx.emit("step", Fields::new().with("module", "db.postgres").with("step", step).with("status", "ok").with("ms", &1));
            *counted.lock().unwrap() += 1;
        }

        Ok(json!({"failed": [], "warned": [], "report_path": "/var/lib/pupitre/report.json"}))
    });

    let input = [
        r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#,
        r#"{"id":2,"cmd":"install","params":{"modules":["db.postgres"],"config":{},"secrets_stdin":false}}"#,
    ]
    .join("\n")
        + "\n";

    let result = server.serve(io::Cursor::new(input.into_bytes()), Dropping { keep: 2, buffer: Buffer::default() });

    assert!(result.unwrap_err().to_string().contains("broken pipe"));
    assert_eq!(*steps.lock().unwrap(), 3);
}

struct Pipe(mpsc::Receiver<Vec<u8>>, Vec<u8>);

impl io::Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.1.is_empty() {
            match self.0.recv() {
                Ok(bytes) => self.1 = bytes,
                Err(_) => return Ok(0),
            }
        }

        let count = buf.len().min(self.1.len());
        buf[..count].copy_from_slice(&self.1[..count]);
        self.1.drain(..count);

        Ok(count)
    }
}

fn follow_server(released: mpsc::Sender<bool>, emit_first: bool) -> Server {
    let mut server = Server::new(options(License::Dev));
    let released = Mutex::new(released);

    server.register("project.logs", move |ctx, _| {
        if emit_first {
            ctx.emit("log", Fields::new().with("line", "dropped on the floor"));
        }

        let done = ctx.channel().wait(Duration::from_secs(5));
        released.lock().unwrap().send(done).unwrap();

        Ok(json!({"lines": []}))
    });

    server
}

const FOLLOW: [&str; 2] = [
    "{\"id\":1,\"cmd\":\"hello\",\"params\":{\"app_version\":\"0.2.0\",\"protocol\":3}}\n",
    "{\"id\":2,\"cmd\":\"project.logs\",\"params\":{\"name\":\"web\",\"process\":\"web\",\"follow\":true}}\n",
];

#[test]
fn the_channel_context_ends_when_standard_input_closes() {
    let (released, done) = mpsc::channel();
    let (writer, reader) = mpsc::channel();

    let served = std::thread::spawn(move || follow_server(released, false).serve(Pipe(reader, Vec::new()), Buffer::default()));

    for line in FOLLOW {
        writer.send(line.as_bytes().to_vec()).unwrap();
    }
    drop(writer);

    assert!(done.recv().unwrap(), "the handler outlived the channel that carried it");
    served.join().unwrap().unwrap();
}

#[test]
fn the_channel_context_ends_when_a_write_fails() {
    let (released, done) = mpsc::channel();
    let (writer, reader) = mpsc::channel();

    let served = std::thread::spawn(move || {
        follow_server(released, true).serve(Pipe(reader, Vec::new()), Dropping { keep: 1, buffer: Buffer::default() })
    });

    for line in FOLLOW {
        writer.send(line.as_bytes().to_vec()).unwrap();
    }

    assert!(done.recv().unwrap(), "the handler outlived the channel that carried it");
    drop(writer);

    assert!(served.join().unwrap().unwrap_err().to_string().contains("broken pipe"));
}

fn limited_server(ran: Arc<Mutex<Vec<String>>>) -> Server {
    let mut server = Server::new(Options { limited: true, ..options(License::Dev) });

    for cmd in ["install", "snapshot", "agent.upgrade", "keys.trust"] {
        let ran = ran.clone();
        server.register(cmd, move |_, _| {
            ran.lock().unwrap().push(cmd.to_string());

            Ok(json!({}))
        });
    }

    server
}

const TRUSTED_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

#[test]
fn a_session_without_the_password_refuses_what_would_make_root() {
    let ran = Arc::new(Mutex::new(Vec::new()));
    let server = limited_server(ran.clone());

    let failure = i18n::isolated(|| server.call("keys.trust", &json!({"public_key": TRUSTED_KEY}), None).unwrap_err());

    assert_eq!(failure.code, ErrorCode::PrivilegeRequired);
    assert!(!failure.fix.is_empty() && failure.message.contains("keys.trust"));
    assert!(ran.lock().unwrap().is_empty());
}

#[test]
fn a_session_without_the_password_still_answers_the_limited_commands() {
    let server = limited_server(Arc::default());

    for cmd in ["snapshot", "ping"] {
        server.call(cmd, &json!({}), None).unwrap();
    }

    server.call("agent.upgrade", &json!({"version": "1.2.0"}), None).unwrap();

    let refused = server.call("agent.upgrade", &json!({"version": "1.2.0", "allow_downgrade": true}), None).unwrap_err();
    assert_eq!(refused.code, ErrorCode::PrivilegeRequired);
}

#[test]
fn a_privileged_session_answers_everything() {
    let mut server = limited_server(Arc::default());
    server.options.limited = false;

    server.call("keys.trust", &json!({"public_key": TRUSTED_KEY}), None).unwrap();
}

#[test]
fn a_refused_command_still_consumes_its_secret_line() {
    let ran = Arc::new(Mutex::new(Vec::new()));
    let server = limited_server(ran.clone());

    let input = [
        r#"{"id":1,"cmd":"hello","params":{"app_version":"0.0.0","protocol":3}}"#,
        r#"{"id":2,"cmd":"install","params":{"modules":["core.system"],"config":{},"secrets_stdin":true}}"#,
        r#"{"core.system":{"password":"s3cret"}}"#,
        r#"{"id":4,"cmd":"snapshot"}"#,
    ]
    .join("\n")
        + "\n";

    let (result, lines) = i18n::isolated(|| serve(&server, &input));

    result.unwrap();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[1].contains(r#""code":"privilege_required""#) && lines[2].contains(r#""id":4,"ok":true"#));
    assert!(!lines.join("\n").contains("s3cret"));
    assert_eq!(*ran.lock().unwrap(), ["snapshot"]);
}

fn server_at(config: ConfigRevision) -> Server {
    let mut server = Server::new(Options { config: Some(Arc::new(move || config)), ..options(License::Dev) });

    for cmd in ["install", "snapshot", "agent.migrate"] {
        server.register(cmd, |_, _| Ok(json!({})));
    }

    server
}

fn install_params() -> Value {
    json!({"config": {}, "modules": ["core.system"], "secrets_stdin": true})
}

#[test]
fn a_configuration_this_binary_cannot_read_closes_the_commands_that_would_read_it() {
    let server = server_at(ConfigRevision { expected: 4, revision: 3, state: ConfigState::Pending });

    let failure = i18n::isolated(|| server.call("install", &install_params(), None).unwrap_err());

    assert_eq!(failure.code, ErrorCode::MigrationRequired);
    assert!(!failure.fix.is_empty());
}

#[test]
fn the_ways_out_stay_open() {
    let server = server_at(ConfigRevision { expected: 4, revision: 3, state: ConfigState::Failed });

    for cmd in ["snapshot", "agent.migrate", "ping"] {
        server.call(cmd, &json!({}), None).unwrap();
    }
}

#[test]
fn a_configuration_at_the_expected_revision_gates_nothing() {
    let server = server_at(ConfigRevision { expected: 4, revision: 4, state: ConfigState::Current });

    server.call("install", &install_params(), None).unwrap();
}

#[test]
fn hello_carries_the_revision_the_machine_is_at() {
    let server = server_at(ConfigRevision { expected: 4, revision: 3, state: ConfigState::Pending });

    let result = server.call("hello", &json!({"app_version": "0.1.0", "protocol": 3}), None).unwrap();

    assert!(result.get().contains(r#""config":{"revision":3,"expected":4,"state":"pending"}"#), "{}", result.get());
}

#[test]
fn a_server_without_a_ledger_says_nothing_of_it() {
    let result = Server::new(options(License::Dev)).call("hello", &json!({"app_version": "0.1.0", "protocol": 3}), None).unwrap();

    assert!(!result.get().contains("config"));
}

#[test]
fn a_sink_taken_from_the_context_emits_on_its_session() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    let ctx = Context::detached(Some(Arc::new(move |event: &str, _| kept.lock().unwrap().push(event.to_string()))));

    let sink = ctx.sink().unwrap();
    drop(ctx);
    sink("step", Fields::new());

    assert_eq!(*seen.lock().unwrap(), ["step"]);
    assert!(Context::detached(None).sink().is_none());
}

#[test]
fn the_license_refusal_sends_the_client_to_the_shared_console() {
    let refusal = license_required();

    assert!(refusal.fix.contains(&platform::console("")) && !refusal.fix.contains('%'), "{}", refusal.fix);
}
