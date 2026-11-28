use std::io::{self, Cursor, Write};
use std::sync::{Arc, Mutex};

use gocompat::json::Value;
use modtest::{EPOCH, FakeSys, Passing};
use modules::Registry;
use protocol::Server;
use time::Duration;

use super::*;

const MYSQL_PASSWORD: &str = "mysql-real-8f3a2c";
const POSTGRES_PASSWORD: &str = "postgres-real-1b7e";

const HELLO_REQUEST: &str = r#"{"id":1,"cmd":"hello","params":{"app_version":"0.0.0-test","protocol":3}}"#;

struct Revealed {
    reader: Reader,
    log_path: String,
    _dir: tempfile::TempDir,
}

impl Revealed {
    fn journal(&self) -> Vec<u8> {
        std::fs::read(&self.log_path).unwrap_or_default()
    }
}

fn reveal_fixture() -> Revealed {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.packages.insert("db-mysql".into(), "8.0.0".into());
        state.packages.insert("db-postgres".into(), "17.0".into());
        state.files.insert(
            "/etc/pupitre/env".into(),
            format!("MYSQL_APP_PASSWORD={MYSQL_PASSWORD}\nPOSTGRES_APP_PASSWORD={POSTGRES_PASSWORD}\n").into_bytes(),
        );
    }

    let mut catalog = Registry::new();
    catalog.register(Passing { env_key: "MYSQL_APP_PASSWORD".into(), ..Passing::new("db.mysql") });
    catalog.register(Passing { env_key: "POSTGRES_APP_PASSWORD".into(), ..Passing::new("db.postgres") });

    let dir = tempfile::tempdir().unwrap();
    let log_path = dir.path().join("pupitre.log").to_string_lossy().into_owned();

    let reader = Reader::new(Options {
        sys: Some(Arc::new(fake)),
        now: Some(modtest::clock(Duration::milliseconds(1))),
        registry: Some(Arc::new(catalog)),
        license: Some(Arc::new(|| License::Dev)),
        agent_version: "0.0.0-test".into(),
        ..Options::default()
    })
    .with_journal(&log_path);

    Revealed { reader, log_path, _dir: dir }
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

fn serve_requests(reader: Reader, requests: &[&str]) -> Vec<Value> {
    let mut server = Server::new(protocol::Options {
        agent_version: "0.0.0-test".into(),
        license: Some(Arc::new(|| license::State { license: License::Dev, enrolled: true })),
        now: Arc::new(|| EPOCH),
        ..protocol::Options::default()
    });
    register_commands(&mut server, Arc::new(reader));

    let out = Buffer::default();
    server.serve(Cursor::new((requests.join("\n") + "\n").into_bytes()), out.clone()).expect("serve");

    let written = out.0.lock().unwrap().clone();

    String::from_utf8(written)
        .unwrap()
        .lines()
        .map(|line| gocompat::json::decode(line.as_bytes()).unwrap_or_else(|error| panic!("output {line:?}: {error:?}")))
        .collect()
}

#[test]
fn service_secret_reveals_the_real_value_on_a_secret_event() {
    let revealed = reveal_fixture();
    let log_path = revealed.log_path.clone();
    let Revealed { reader, _dir, .. } = revealed;

    let lines = serve_requests(
        reader,
        &[HELLO_REQUEST, r#"{"id":2,"cmd":"service.secret","params":{"id":"db.mysql","key":"MYSQL_APP_PASSWORD"}}"#],
    );

    let event = lines.iter().find(|line| line["event"] == "secret").expect("no secret event on the stream");
    assert_eq!(event["value"], MYSQL_PASSWORD, "the secret event carries the real value");
    assert_eq!(event["key"], "MYSQL_APP_PASSWORD");

    let response = lines.iter().find(|line| line["id"] == 2 && !line["ok"].is_null()).expect("no response for the reveal");
    assert_eq!(response["ok"], true, "{response}");

    let result = &response["result"];
    assert_eq!(result["key"], "MYSQL_APP_PASSWORD");
    assert!(result.get("value").is_none(), "the value leaked into the result envelope: {result}");
    assert!(!response.to_string().contains(MYSQL_PASSWORD), "the value leaked into the response line: {response}");

    let journal = std::fs::read(&log_path).unwrap_or_default();
    assert!(!String::from_utf8_lossy(&journal).contains(MYSQL_PASSWORD), "the value leaked into the agent journal");
}

#[test]
fn service_secret_refuses_a_key_of_another_module() {
    let revealed = reveal_fixture();

    let error = revealed.reader.service_secret("db.mysql", "POSTGRES_APP_PASSWORD").expect_err("a foreign module's key is refused");
    assert_eq!(error.downcast_ref::<protocol::Error>().map(|refusal| refusal.code), Some(ErrorCode::BadRequest), "{error}");
    assert!(!error.to_string().contains(POSTGRES_PASSWORD), "the refusal quoted the value: {error}");

    assert!(!String::from_utf8_lossy(&revealed.journal()).contains(POSTGRES_PASSWORD), "a value leaked into the agent journal");
}

#[test]
fn service_secret_refuses_an_unknown_key_and_module() {
    let revealed = reveal_fixture();

    assert!(revealed.reader.service_secret("db.mysql", "GITHUB_TOKEN").is_err(), "a key the module does not own must be refused");

    assert_eq!(code(revealed.reader.service_secret("db.redis", "REDIS_PASSWORD")), ErrorCode::ServiceNotFound);
}
