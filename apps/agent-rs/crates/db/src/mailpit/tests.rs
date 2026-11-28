use contract::StepStatus;
use modtest::{DOWNLOADED, FakeSys, Options, UnitState, digest, new_context};
use modules::download;
use modules::{Context, Module as _, StepError};
use serde_json::{Value, json};

use super::manifest::{ID, manifest};
use super::module::{BIN_PATH, DATA_DIR, DATABASE, Module, PROGRAM, RELEASE, UNIT, UNIT_PATH};

const VERSION: &str = "1.31.1";
const NEWER: &str = "1.32.0";

fn asset() -> String {
    (RELEASE.asset)("")
}

fn release_document(sha: &str) -> String {
    format!(r#"{{"assets":[{{"name":"{}","digest":"sha256:{sha}"}}]}}"#, asset())
}

fn publish(fake: &FakeSys, version: &str) {
    fake.lock().answer(
        &format!("-w %{{redirect_url}} https://github.com/axllent/mailpit/releases/latest/download/{}", asset()),
        &format!("https://github.com/axllent/mailpit/releases/download/v{version}/{}", asset()),
    );
}

fn machine(published: &str) -> FakeSys {
    let fake = FakeSys::new();
    publish(&fake, published);

    {
        let mut state = fake.lock();
        state.users.insert("dev".into(), "/home/dev".into());
        state.answer("api.github.com/repos/axllent/mailpit/releases/tags/v", &release_document(&digest(DOWNLOADED)));
        state.archives.insert(format!("{}/{}", download::DIR, asset()), vec![PROGRAM.to_string()]);
    }

    fake
}

fn context(fake: &FakeSys, values: Value) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(values), ..Options::default() })
}

fn run(fake: &FakeSys, values: Value) -> Context {
    let ctx = context(fake, values);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    ctx
}

fn restarts(fake: &FakeSys) -> usize {
    fake.lock().restarts.get(UNIT).copied().unwrap_or_default()
}

fn unit_file(fake: &FakeSys) -> String {
    fake.lock().files.get(UNIT_PATH).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

#[test]
fn first_install_lays_down_the_binary_and_the_service_on_the_loopback() {
    let fake = machine(VERSION);

    let ctx = run(&fake, json!({"smtp_port": 1025, "http_port": 8025}));

    assert!(fake.lock().files.get(BIN_PATH).is_some_and(|binary| !binary.is_empty()), "the binary must land under /usr/local/bin");

    let unit = unit_file(&fake);
    for want in [
        "--smtp 127.0.0.1:1025".to_string(),
        "--listen 127.0.0.1:8025".to_string(),
        "User=dev".to_string(),
        format!("--database {DATABASE}"),
    ] {
        assert!(unit.contains(&want), "the unit lacks {want:?}:\n{unit}");
    }

    assert_eq!(fake.lock().units.get(UNIT).copied(), Some(UnitState::Active), "the service must be enabled");
    assert_eq!(fake.lock().owners.get(DATA_DIR).map(String::as_str), Some("dev:dev"), "the data folder belongs to dev");

    let status = Module.status(&ctx).unwrap();
    assert!(
        status.installed && status.configured && status.version == VERSION && status.port == 8025 && status.unit == UNIT,
        "status = {status:?}"
    );
}

#[test]
fn replay_mutates_nothing() {
    let fake = machine(VERSION);
    run(&fake, json!({}));

    fake.lock().mutations.clear();
    let ctx = run(&fake, json!({}));

    assert!(fake.lock().mutations.is_empty(), "a replay must not touch the machine:\n  {}", fake.lock().mutations.join("\n  "));

    for event in ctx.events().iter().filter(|event| event.status != StepStatus::Start) {
        assert_eq!(event.status, StepStatus::Skip, "step {}", event.step);
    }

    assert_eq!(restarts(&fake), 1, "once is the first start");
}

#[test]
fn a_changed_port_rewrites_the_unit_and_restarts() {
    let fake = machine(VERSION);
    run(&fake, json!({}));

    run(&fake, json!({"http_port": 8125}));

    assert!(
        unit_file(&fake).contains("--listen 127.0.0.1:8125") && restarts(&fake) == 2,
        "unit = {}, restarts = {}",
        unit_file(&fake),
        restarts(&fake)
    );
}

#[test]
fn a_wrong_digest_is_refused() {
    let fake = machine(VERSION);
    fake.lock().answer("api.github.com/repos/axllent/mailpit/releases/tags/v", &release_document(&"0".repeat(64)));

    Module.install(&context(&fake, json!({}))).expect_err("an archive whose digest is not the published one must be refused");
}

#[test]
fn upgrade_follows_the_release_and_restarts() {
    let fake = machine(VERSION);
    run(&fake, json!({}));

    publish(&fake, NEWER);

    Module.upgrade(&context(&fake, json!({}))).unwrap();

    let recorded = download::recorded(&context(&fake, json!({})), ID);
    assert!(recorded == NEWER && restarts(&fake) == 2, "recorded = {recorded:?}, restarts = {}", restarts(&fake));
}

#[test]
fn upgrade_on_the_latest_release_leaves_the_service_running() {
    let fake = machine(VERSION);
    run(&fake, json!({}));

    let ctx = context(&fake, json!({}));
    Module.upgrade(&ctx).unwrap();

    assert_eq!(restarts(&fake), 1, "mailpit restarted without a new binary");

    for event in ctx.events().iter().filter(|event| event.status != StepStatus::Start) {
        assert_eq!(event.status, StepStatus::Skip, "{}", event.step);
    }
}

#[test]
fn uninstall_keeps_the_messages() {
    let fake = machine(VERSION);
    run(&fake, json!({}));
    fake.lock().files.insert(DATABASE.into(), b"sqlite".to_vec());

    Module.uninstall(&context(&fake, json!({}))).unwrap();

    let state = fake.lock();
    assert!(!state.files.contains_key(BIN_PATH) && state.units.get(UNIT) != Some(&UnitState::Active), "the binary and the unit must go");
    assert!(!state.files.contains_key(UNIT_PATH), "the unit file must go");
    assert!(state.files.contains_key(DATABASE), "the caught messages are the client's");
}

#[test]
fn failed_install_carries_its_replay_command() {
    let fake = machine(VERSION);
    fake.lock().fail_program("tar", "tar: Unexpected EOF in archive");

    let error = Module.install(&context(&fake, json!({}))).expect_err("expected the install to fail");

    let step = error.downcast_ref::<StepError>();
    assert!(step.is_some_and(|step| step.replay == format!("sudo pupitred install --only={ID}")), "unexpected error: {error:?}");
}
