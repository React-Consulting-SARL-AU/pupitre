use contract::StepStatus;
use gocompat::json::Value;
use modtest::{DOWNLOADED, FakeSys, Options, digest, new_context};
use modules::{Context, Module as _, StepError};
use serde_json::json;

use super::manifest::manifest;
use super::module::{POINTER_PATH, binary_path, platform};
use super::{ID, Module, SERVER_DIR};

const LATEST_REDIRECT: &str = "https://github.com/zed-industries/zed/releases/download/v1.18.1/zed-remote-server-linux-x86_64.gz";

fn latest() -> Value {
    json!({"version": "latest"})
}

fn context(fake: &FakeSys, values: Value) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(values), ..Options::default() })
}

fn machine() -> FakeSys {
    let fake = FakeSys::new();
    let mut state = fake.lock();
    state.users.insert("dev".into(), "/home/dev".into());
    state.answer("redirect_url", LATEST_REDIRECT);
    state.answer(
        "api.github.com/repos/zed-industries/zed/releases/tags/",
        &format!(r#"{{"assets":[{{"name":"zed-remote-server-linux-{}.gz","digest":"sha256:{}"}}]}}"#, platform(), digest(DOWNLOADED)),
    );
    drop(state);

    fake
}

fn install(fake: &FakeSys, values: Value) -> Context {
    let ctx = context(fake, values);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    for event in ctx.events() {
        assert_ne!(event.status, StepStatus::Fail, "step {} failed", event.step);
    }

    ctx
}

fn present(fake: &FakeSys, path: &str) -> bool {
    fake.lock().files.get(path).is_some_and(|content| !content.is_empty())
}

fn pointer(fake: &FakeSys) -> String {
    fake.lock().files.get(POINTER_PATH).map(|raw| String::from_utf8_lossy(raw).trim().to_string()).unwrap_or_default()
}

#[test]
fn the_remote_server_lands_where_zed_looks_for_it() {
    let fake = machine();

    install(&fake, latest());

    let binary = format!("{SERVER_DIR}/zed-remote-server-stable-1.18.1");
    assert!(present(&fake, &binary), "Zed expects {binary}");
    assert!(!present(&fake, &format!("{binary}.gz")), "the compressed download must not stay behind");

    let state = fake.lock();
    assert!(
        state.modes.get(&binary) == Some(&0o755) && state.owners.get(&binary).map(String::as_str) == Some("dev:dev"),
        "the server must be executable by dev, mode {:?} owner {:?}",
        state.modes.get(&binary),
        state.owners.get(&binary)
    );
}

#[test]
fn a_pinned_version_is_downloaded_as_asked() {
    let fake = machine();

    install(&fake, json!({"version": "1.17.4"}));

    let commands = fake.lock().commands().join("\n");
    assert!(
        commands.contains("https://zed.dev/api/releases/stable/1.17.4/zed-remote-server-linux-"),
        "a pinned version is fetched without resolving anything:\n{commands}"
    );
    assert!(!commands.contains("redirect_url"), "only latest needs the redirect resolved:\n{commands}");
    assert!(present(&fake, &binary_path("1.17.4")), "the pinned server must be there");
}

#[test]
fn replay_mutates_nothing() {
    let fake = machine();
    install(&fake, latest());

    fake.lock().mutations.clear();
    let ctx = install(&fake, latest());

    let mutations = fake.lock().mutations.clone();
    assert!(mutations.is_empty(), "a replay must not touch the machine:\n  {}", mutations.join("\n  "));

    for event in ctx.events() {
        assert_eq!(event.status, StepStatus::Skip, "step {}", event.step);
    }
}

#[test]
fn a_replay_keeps_the_installed_version_and_upgrade_moves_it() {
    let fake = machine();
    install(&fake, latest());

    fake.lock().answer("redirect_url", &LATEST_REDIRECT.replacen("v1.18.1", "v1.19.0", 1));
    fake.lock().mutations.clear();

    let ctx = install(&fake, latest());

    assert!(
        fake.lock().mutations.is_empty() && !present(&fake, &binary_path("1.19.0")),
        "a replay must not fetch a newer server: {:?}",
        fake.lock().mutations
    );
    assert_eq!(pointer(&fake), "1.18.1", "the record must still name the installed version");

    Module.upgrade(&ctx).unwrap();

    assert!(
        present(&fake, &binary_path("1.19.0")) && pointer(&fake) == "1.19.0",
        "upgrade must lay the newer server and record it: {:?}",
        pointer(&fake)
    );
    assert!(!fake.lock().files.contains_key(&binary_path("1.18.1")), "the previous server is one Zed no longer asks for");
}

#[test]
fn a_server_whose_digest_differs_is_refused() {
    let fake = machine();
    fake.lock().answer(
        "api.github.com/repos/zed-industries/zed/releases/tags/",
        &format!(r#"{{"assets":[{{"name":"zed-remote-server-linux-{}.gz","digest":"sha256:{}"}}]}}"#, platform(), "0".repeat(64)),
    );

    assert!(Module.install(&context(&fake, latest())).is_err(), "a digest that differs must fail the install");
    assert!(!fake.lock().files.contains_key(&binary_path("1.18.1")), "the refused server reached its destination");
}

#[test]
fn status_names_the_installed_version() {
    let fake = machine();
    install(&fake, latest());

    let status = Module.status(&context(&fake, latest())).unwrap();
    assert!(status.installed && status.configured && status.version == "1.18.1", "unexpected status: {status:?}");
}

#[test]
fn uninstall_takes_back_the_server_only() {
    let fake = machine();
    install(&fake, latest());
    fake.lock().files.insert(binary_path("0.9.9"), b"placed by the client".to_vec());

    Module.uninstall(&context(&fake, latest())).unwrap();

    assert!(!present(&fake, &binary_path("1.18.1")) && !present(&fake, POINTER_PATH), "the server and its record go with the module");
    assert!(present(&fake, &binary_path("0.9.9")), "a server the client put there is not the module's to remove");
}

#[test]
fn an_unreachable_release_carries_its_replay_command() {
    let fake = machine();
    fake.lock().answers.clear();
    fake.lock().fail_program("curl", "curl: (6) Could not resolve host: zed.dev");

    let refused = Module.install(&context(&fake, latest())).unwrap_err();

    let step = refused.downcast_ref::<StepError>().unwrap_or_else(|| panic!("unexpected error: {refused:?}"));
    assert_eq!(step.replay, format!("sudo pupitred install --only={ID}"));
}
