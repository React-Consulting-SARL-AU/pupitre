use contract::StepStatus;
use modtest::{FakeSys, Options, new_context};
use modules::{Context, Module as _, StepError};
use serde_json::json;

use super::manifest::manifest;
use super::{ID, Module};
use crate::{mise, shell};

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(json!({"rust_versions": ["1.98"]})), ..Options::default() })
}

fn run(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn commands(fake: &FakeSys) -> String {
    fake.lock().commands().join("\n")
}

fn zshenv(fake: &FakeSys) -> String {
    fake.lock().files.get(shell::ENV_PATH).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

#[test]
fn install_puts_rust_and_cargo_binaries_on_path() {
    let fake = FakeSys::new();
    let ctx = context(&fake);

    run(&ctx);

    assert!(commands(&fake).contains("(dev) mise use -g -y rust@1.98"), "rust not installed:\n{}", commands(&fake));

    for want in [r#"export PATH="$HOME/.cargo/bin:$PATH""#, r#"export PATH="$HOME/.local/share/mise/shims:$PATH""#] {
        assert!(zshenv(&fake).contains(want), ".zshenv lacks {want:?}:\n{}", zshenv(&fake));
    }

    let status = Module.status(&ctx).unwrap();
    assert!(status.installed && status.configured && status.version.starts_with("rust 1.98"), "status = {status:?}");
}

#[test]
fn replay_mutates_nothing() {
    let fake = FakeSys::new();
    run(&context(&fake));

    fake.lock().mutations.clear();
    let ctx = context(&fake);
    run(&ctx);

    assert!(fake.lock().mutations.is_empty(), "a replay must not touch the machine:\n  {}", fake.lock().mutations.join("\n  "));

    for event in ctx.events() {
        assert_eq!(event.status, StepStatus::Skip, "step {}", event.step);
    }
}

#[test]
fn uninstall_takes_back_the_toolchain_and_the_path() {
    let fake = FakeSys::new();
    run(&context(&fake));

    Module.uninstall(&context(&fake)).unwrap();

    let state = fake.lock();
    assert!(
        !state.tools.contains_key("rust") && state.versions.get("rust").is_none_or(Vec::is_empty),
        "the toolchain must go: {:?} / {:?}",
        state.tools,
        state.versions
    );
    drop(state);

    assert!(!zshenv(&fake).contains(ID), "the path block must go:\n{}", zshenv(&fake));
}

#[test]
fn failed_install_carries_its_replay_command() {
    let fake = FakeSys::new();
    fake.lock().files.insert(mise::PATH.into(), b"mise".to_vec());
    fake.lock().fail_program("mise", "mise: rustup unreachable");

    let refused = Module.install(&context(&fake)).unwrap_err();

    let step = refused.downcast_ref::<StepError>().unwrap_or_else(|| panic!("unexpected error: {refused:?}"));
    assert_eq!(step.replay, format!("sudo pupitred install --only={ID}"));
}

#[test]
fn the_manifest_is_one_the_registry_takes() {
    let mut registry = modules::Registry::new();
    crate::register(&mut registry);

    assert_eq!(registry.get(ID).map(|module| module.manifest().id), Some(ID.to_string()));
}
