use std::collections::BTreeMap;

use contract::StepStatus;
use gocompat::json::Value;
use modtest::{FakeSys, Options, new_context};
use modules::{Context, Module as _};
use serde_json::json;

use super::manifest::manifest;
use super::{ID, Module};
use crate::shell;

fn values() -> Value {
    json!({"ruby_versions": ["3.4"], "bundler": true})
}

fn context(fake: &FakeSys, chosen: Value) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(chosen), ..Options::default() })
}

fn run(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn statuses(ctx: &Context) -> BTreeMap<String, StepStatus> {
    ctx.events().into_iter().map(|event| (event.step, event.status)).collect()
}

fn commands(fake: &FakeSys) -> String {
    fake.lock().commands().join("\n")
}

#[test]
fn install_brings_the_headers_then_ruby_and_bundler() {
    let fake = FakeSys::new();
    let ctx = context(&fake, values());

    run(&ctx);

    let commands = commands(&fake);
    for want in ["libyaml-dev", "(dev) mise use -g -y ruby@3.4", "(dev) gem install bundler --no-document"] {
        assert!(commands.contains(want), "command {want:?} not run:\n{commands}");
    }

    let env = fake.lock().files.get(shell::ENV_PATH).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default();
    assert!(env.contains(r#"export PATH="$HOME/.bundle/bin:$PATH""#), ".zshenv lacks the bundler binaries:\n{env}");

    let status = Module.status(&ctx).unwrap();
    assert!(status.installed && status.version == "ruby 3.4", "status = {status:?}");

    contract::validate_value("ServiceStatusResult", &status.service(&manifest())).unwrap();
}

#[test]
fn bundler_is_skipped_when_not_asked_for() {
    let fake = FakeSys::new();
    let ctx = context(&fake, json!({"ruby_versions": ["3.3"], "bundler": false}));

    run(&ctx);

    assert_eq!(statuses(&ctx)["install-bundler"], StepStatus::Skip, "steps = {:?}", statuses(&ctx));
}

#[test]
fn bundler_failure_only_warns() {
    let fake = FakeSys::new();
    fake.lock().fail_program("gem", "ERROR: While executing gem ... (Gem::FilePermissionError)");
    let ctx = context(&fake, values());

    Module.install(&ctx).unwrap();

    assert_eq!(statuses(&ctx)["install-bundler"], StepStatus::Ok, "steps = {:?}", statuses(&ctx));
}

#[test]
fn replay_on_an_installed_machine_changes_nothing() {
    let fake = FakeSys::new();
    run(&context(&fake, values()));

    let mutations = fake.lock().mutations.len();
    let ctx = context(&fake, values());
    run(&ctx);

    for (step, status) in statuses(&ctx) {
        assert_eq!(status, StepStatus::Skip, "replay: {step}");
    }

    let state = fake.lock();
    assert_eq!(state.mutations.len(), mutations, "replay wrote to the machine: {:?}", &state.mutations[mutations..]);
}

#[test]
fn failed_step_reports_its_replay_command() {
    let fake = FakeSys::new();
    fake.lock().fail_package("libyaml-dev", "E: Unable to locate package libyaml-dev");
    let ctx = context(&fake, values());

    Module.install(&ctx).unwrap_err();

    let last = ctx.events().pop().unwrap();
    assert!(last.status == StepStatus::Fail && last.replay == format!("sudo pupitred install --only={ID}"), "unexpected event: {last:?}");
}

#[test]
fn upgrade_refreshes_bundler_under_the_new_patch() {
    let fake = FakeSys::new();
    run(&context(&fake, values()));

    let bundler = "mise x ruby@3.4 -- gem install bundler";
    let installs = commands(&fake).matches(bundler).count();
    fake.lock().upgrades.insert("mise:ruby@3.4".into(), "3.4.5".into());

    Module.upgrade(&context(&fake, values())).unwrap();

    let commands = commands(&fake);
    assert_eq!(commands.matches(bundler).count(), installs + 1, "bundler must be installed once more, under ruby 3.4:\n{commands}");

    let again = context(&fake, values());
    Module.upgrade(&again).unwrap();

    assert_eq!(statuses(&again)["install-bundler"], StepStatus::Skip, "nothing moved, bundler stays");
}
