use contract::{ErrorCode, StepStatus};
use gocompat::json::Value;
use modtest::{FakeSys, Options, UnitState, new_context};
use modules::{Context, Module as _, Preflighter as _};
use runtime::mise;
use serde_json::json;

use super::manifest::manifest;
use super::module::{CLI, RUNTIME_DIR, UNIT_PATH, VERSIONS_DIR};
use super::pair::read_pairing;
use super::{DEFAULT_PORT, ID, Module, UNIT, pair};
use crate::testing::{commands, every_step_skipped, present, step_error, text, untouched_by};

const VERSION: &str = "0.1.15";
const TOKEN: &str = "5L9XCQMDQH6F";

fn machine() -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().files.insert(mise::PATH.into(), b"mise".to_vec());
    fake.lock().tools.insert("node".into(), "24.16.0".into());
    fake.lock().upgrades.insert(format!("mise:{}@{}", CLI.tool, mise::LATEST), VERSION.into());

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

fn fetched(fake: &FakeSys, version: &str) {
    for dir in [RUNTIME_DIR.to_string(), VERSIONS_DIR.to_string(), format!("{VERSIONS_DIR}/{version}")] {
        fake.lock().dirs.insert(dir);
    }

    fake.lock().files.insert(format!("{VERSIONS_DIR}/{version}/.install-complete"), format!("{version}\n").into_bytes());
    fake.lock().files.insert(format!("{VERSIONS_DIR}/{version}/t3"), b"binary".to_vec());
}

fn active(fake: &FakeSys) -> bool {
    fake.lock().units.get(UNIT) == Some(&UnitState::Active)
}

fn pairing_output() -> String {
    format!(
        "Pairing with vps (http://127.0.0.1:3773).\nPairing URL: http://127.0.0.1:3773/pair#token={TOKEN}\nApp link: t3code://pair?pairingUrl=http%3A%2F%2F127.0.0.1%3A3773%2Fpair%23token%3D{TOKEN}\nToken: {TOKEN}\nExpires: 2026-12-09T19:25:30.086Z\n"
    )
}

#[test]
fn the_folders_the_launcher_leaves_world_writable_are_closed_once() {
    let fake = machine();
    let opened = ["/home/dev/.t3", RUNTIME_DIR, VERSIONS_DIR];

    fetched(&fake, VERSION);
    for dir in opened {
        fake.lock().dirs.insert(dir.to_string());
        fake.lock().modes.insert(dir.to_string(), 0o777);
    }

    run(&fake, json!({}));

    for dir in opened {
        assert_eq!(fake.lock().modes.get(dir), Some(&0o755), "{dir}:\n{}", commands(&fake));
    }
    assert!(
        fake.lock().calls.iter().any(|call| call.user == "dev" && call.argv.first().is_some_and(|program| program == "chmod")),
        "dev closes its own folders, root never follows a link there:\n{}",
        commands(&fake)
    );

    let before = fake.lock().calls.len();
    run(&fake, json!({}));

    assert!(!fake.lock().calls[before..].iter().any(|call| call.argv.first().is_some_and(|program| program == "chmod")));
}

#[test]
fn the_manifest_is_the_contract_s() {
    contract::validate_value("Manifest", &manifest()).unwrap();
}

#[test]
fn first_install_fetches_the_runtime_and_serves_on_the_loopback() {
    let fake = machine();

    run(&fake, json!({}));

    assert!(
        fake.lock().calls.iter().any(|call| call.user == "dev" && call.argv == [CLI.path(), "--version".to_string()]),
        "the runtime must be fetched by dev at install:\n{}",
        commands(&fake)
    );

    let unit = text(&fake, UNIT_PATH);
    let exec = format!("ExecStart={} serve --host 127.0.0.1 --port {DEFAULT_PORT} --no-browser", CLI.path());
    for want in [exec.as_str(), "User=dev", mise::SHIMS_DIR, mise::BIN_DIR] {
        assert!(unit.contains(want), "the unit lacks {want:?}:\n{unit}");
    }

    assert!(active(&fake), "the server must be enabled");

    let status = Module.status(&context(&fake, json!({}))).unwrap();
    assert!(status.installed && status.configured && status.unit == UNIT && status.port == DEFAULT_PORT, "status = {status:?}");
    contract::validate_value("ServiceStatusResult", &status.service(&manifest())).unwrap();
}

#[test]
fn a_chosen_port_reaches_the_unit_and_restarts_the_server() {
    let fake = machine();
    run(&fake, json!({}));
    fake.lock().restarts.clear();

    Module.configure(&context(&fake, json!({"port": 4100}))).unwrap();

    assert!(text(&fake, UNIT_PATH).contains("--port 4100"), "{}", text(&fake, UNIT_PATH));
    assert_eq!(fake.lock().restarts.get(UNIT).copied().unwrap_or_default(), 1, "the server must restart on its new port");
}

#[test]
fn replay_mutates_nothing() {
    let fake = machine();
    run(&fake, json!({}));
    fetched(&fake, VERSION);

    let ctx = untouched_by(&fake, || run(&fake, json!({})));

    every_step_skipped(&ctx);
}

#[test]
fn an_upgrade_restarts_on_the_new_runtime_and_drops_the_old_one() {
    let fake = machine();
    run(&fake, json!({}));
    fetched(&fake, VERSION);
    fetched(&fake, "0.1.16");
    fake.lock().upgrades.insert(format!("mise:{}", CLI.tool), "0.1.16".into());
    fake.lock().restarts.clear();

    Module.upgrade(&context(&fake, json!({}))).unwrap();

    assert_eq!(fake.lock().restarts.get(UNIT).copied().unwrap_or_default(), 1, "the server must restart on the new runtime");
    assert!(
        !present(&fake, &format!("{VERSIONS_DIR}/{VERSION}/t3")) && present(&fake, &format!("{VERSIONS_DIR}/0.1.16/t3")),
        "only the runtime the launcher runs stays:\n{}",
        commands(&fake)
    );
}

#[test]
fn uninstall_takes_the_service_and_the_runtime_and_keeps_the_threads() {
    let fake = machine();
    run(&fake, json!({}));
    fetched(&fake, VERSION);
    fake.lock().files.insert("/home/dev/.t3/userdata/statev2.sqlite".into(), b"threads".to_vec());

    Module.uninstall(&context(&fake, json!({}))).unwrap();

    assert!(!present(&fake, UNIT_PATH) && !active(&fake), "the service must go");
    assert!(!present(&fake, &format!("{RUNTIME_DIR}/versions/{VERSION}/t3")), "the fetched runtime must go");
    assert!(present(&fake, "/home/dev/.t3/userdata/statev2.sqlite"), "projects and threads stay");
    assert!(commands(&fake).contains(&format!("mise uninstall {}@{VERSION}", CLI.tool)), "the CLI must go:\n{}", commands(&fake));
}

#[test]
fn a_runtime_that_cannot_be_fetched_names_its_replay() {
    let fake = machine();
    fake.lock().fail_line("--version", "t3: checksum mismatch for t3-0.1.15-linux-arm64.tar.gz");
    let ctx = context(&fake, json!({}));

    let error = Module.install(&ctx).expect_err("the install must fail");

    assert_eq!(step_error(&error).replay, format!("sudo pupitred install --only={ID}"));
    let last = ctx.events().pop().unwrap();
    assert_eq!((last.step.as_str(), last.status), ("fetch-runtime", StepStatus::Fail));
}

#[test]
fn a_port_already_listened_on_is_refused_before_the_install() {
    let fake = machine();
    fake.lock().listen.insert(DEFAULT_PORT);

    let problems = Module.preflight(&context(&fake, json!({})));

    assert_eq!(problems.len(), 1, "{problems:?}");
}

#[test]
fn pairing_returns_the_loopback_address_and_keeps_the_token_out_of_the_journal() {
    let fake = machine();
    run(&fake, json!({}));
    fake.lock().answer("pair --ttl 5m", &pairing_output());
    let ctx = context(&fake, json!({}));

    let paired = pair(&ctx, "MacBook Pro.local").unwrap();

    assert_eq!(paired.url, format!("http://127.0.0.1:3773/pair#token={TOKEN}"));
    assert_eq!(paired.expires_at, "2026-12-09T19:25:30.086Z");
    assert!(
        fake.lock().calls.iter().any(|call| call.user == "dev" && call.argv.ends_with(&["--label".into(), "MacBook Pro.local".into()])),
        "pair runs as dev under the device's name:\n{}",
        commands(&fake)
    );

    for line in ctx.output() {
        assert!(!line.contains(TOKEN), "the token leaked into the journal: {line}");
    }
}

#[test]
fn pairing_a_stopped_or_absent_server_is_refused() {
    let absent = machine();
    let refused = pair(&context(&absent, json!({})), "mac").unwrap_err();
    let refused = refused.downcast_ref::<protocol::Error>().unwrap();
    assert_eq!(refused.code, ErrorCode::ServiceNotFound);

    let stopped = machine();
    run(&stopped, json!({}));
    stopped.lock().units.insert(UNIT.into(), UnitState::Inactive);
    let refused = pair(&context(&stopped, json!({})), "mac").unwrap_err();
    let refused = refused.downcast_ref::<protocol::Error>().unwrap();
    assert!(refused.code == ErrorCode::BadRequest && !refused.fix.is_empty(), "{refused:?}");
}

#[test]
fn only_a_loopback_address_with_its_token_and_expiry_is_read() {
    assert!(read_pairing(&pairing_output()).is_some());

    for output in [
        "Pairing URL: http://203.0.113.4:3773/pair#token=X\nExpires: 2026-12-09T19:25:30Z",
        "Pairing URL: http://127.0.0.1:3773/\nExpires: 2026-12-09T19:25:30Z",
        "Pairing URL: http://127.0.0.1:3773/pair#token=X",
        "",
    ] {
        assert!(read_pairing(output).is_none(), "read {output:?}");
    }
}
