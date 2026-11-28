use std::sync::Arc;

use contract::ServiceState;
use gocompat::context::Context as Channel;
use modtest::{FakeSys, Passing, UnitState};
use modules::{Engine, Registry};
use time::Duration;

use super::*;

struct ServiceEngine {
    engine: Arc<Engine>,
    _dir: tempfile::TempDir,
}

fn service_engine(fake: &FakeSys) -> ServiceEngine {
    let mut registry = Registry::new();
    registry.register(Passing { unit: "demo".into(), port: 8080, env_key: "DEMO_PASSWORD".into(), ..Passing::new("tool.demo") });
    fake.lock().packages.insert("tool-demo".into(), "1.0".into());

    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();

    let mut engine = Engine::new(Arc::new(registry), Arc::new(fake.clone()));
    engine.now = Some(modtest::clock(Duration::milliseconds(10)));
    engine.license = Some(Arc::new(|| License::Dev));
    engine.report_path = path("report.json");
    engine.log_path = path("pupitre.log");
    engine.install_path = "/etc/pupitre/install.json".into();
    engine.lock_path = path("install.lock");

    ServiceEngine { engine: Arc::new(engine), _dir: dir }
}

fn code_of<T>(result: &Result<T>) -> Option<ErrorCode> {
    result.as_ref().err()?.downcast_ref::<protocol::Error>().map(|refusal| refusal.code)
}

#[test]
fn driving_a_service_waits_behind_the_run_lock_and_reading_does_not() {
    let fake = FakeSys::new();
    fake.lock().units.insert("demo".into(), UnitState::Failed);
    fake.lock().answer("journalctl -u demo", "demo: exited\n");

    let served = service_engine(&fake);
    let _held = sys::lock::acquire(&served.engine.lock_path).unwrap().expect("the lock is free");
    let reader = Reader::from_engine(&served.engine, Options::default());

    for (name, result) in [
        ("start", reader.start_service("tool.demo")),
        ("stop", reader.stop_service("tool.demo")),
        ("restart", reader.restart_service("tool.demo")),
    ] {
        assert_eq!(code_of(&result), Some(ErrorCode::Busy), "{name} under a held lock");
    }

    assert_eq!(fake.lock().units["demo"], UnitState::Failed, "the unit moved behind a held lock");

    let lines = reader.service_logs("tool.demo", 0).unwrap();
    assert_eq!(lines.join(""), "demo: exited");
}

#[test]
fn a_start_systemd_refuses_says_so_and_points_at_the_logs() {
    let fake = FakeSys::new();
    fake.lock().units.insert("demo".into(), UnitState::Failed);
    fake.lock().fail_program("systemctl", "Job for demo.service failed because the control process exited with error code.");

    let served = service_engine(&fake);
    let reader = Reader::from_engine(&served.engine, Options::default());

    let error = i18n::isolated(|| reader.start_service("tool.demo")).expect_err("refused");
    let refusal = error.downcast_ref::<protocol::Error>().expect("an internal error carrying systemd's own words");

    assert_eq!(refusal.code, ErrorCode::Internal);
    assert!(
        refusal.message.contains("control process exited") && refusal.fix.contains("service.logs tool.demo"),
        "message = {:?}, fix = {:?}",
        refusal.message,
        refusal.fix
    );
}

#[test]
fn an_action_answers_the_real_state_without_the_credentials() {
    let fake = FakeSys::new();
    fake.lock().units.insert("demo".into(), UnitState::Failed);

    let served = service_engine(&fake);
    let reader = Reader::from_engine(&served.engine, Options::default());

    let status = reader.service_status("tool.demo").unwrap();
    assert!(status.state == ServiceState::Failed && !status.credentials.is_empty(), "before: {status:?}");

    let started = reader.start_service("tool.demo").unwrap();
    assert!(started.state == ServiceState::Running && started.unit == "demo" && started.credentials.is_empty(), "after start: {started:?}");

    let stopped = reader.stop_service("tool.demo").unwrap();
    assert_eq!(stopped.state, ServiceState::Stopped);
}

#[test]
fn the_journal_is_read_with_the_default_tail_and_followed_by_journalctl() {
    let fake = FakeSys::new();
    fake.lock().units.insert("demo".into(), UnitState::Active);
    fake.lock().answer("journalctl", "demo: ready\n");

    let served = service_engine(&fake);
    let reader = Reader::from_engine(
        &served.engine,
        Options { follow: FollowOptions { limit: Duration::minutes(1), ..FollowOptions::default() }, ..Options::default() },
    );

    reader.service_logs("tool.demo", 0).unwrap();

    let mut got = Vec::new();
    reader.follow_service(&Channel::background(), "tool.demo", 3, &mut |line| got.push(line.to_string())).unwrap();

    let journal: Vec<String> = fake.lock().commands().into_iter().filter(|command| command.starts_with("journalctl")).collect();

    assert_eq!(journal.join(" | "), "journalctl -u demo -n 120 --no-pager -o cat | journalctl -u demo -n 3 --no-pager -o cat -f");
    assert_eq!(got.join(""), "demo: ready");
}
