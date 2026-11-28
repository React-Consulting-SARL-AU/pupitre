use contract::StepStatus;
use gocompat::json::Value;
use modtest::{FakeSys, Options, new_context};
use modules::{Context, Module as _};
use serde_json::json;

use super::manifest::manifest;
use super::{ID, Module};
use crate::shell;

fn context(fake: &FakeSys, values: Value) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(values), ..Options::default() })
}

fn run(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn zshenv(fake: &FakeSys) -> String {
    fake.lock().files.get(shell::ENV_PATH).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

#[test]
fn install_puts_go_and_its_binaries_on_path() {
    let fake = FakeSys::new();
    let ctx = context(&fake, json!({"go_versions": ["1.25"]}));

    run(&ctx);

    let commands = fake.lock().commands().join("\n");
    assert!(commands.contains("(dev) mise use -g -y go@1.25"), "go not installed:\n{commands}");

    let env = zshenv(&fake);
    for want in
        [r#"export GOPATH="$HOME/go""#, r#"export PATH="$HOME/go/bin:$PATH""#, r#"export PATH="$HOME/.local/share/mise/shims:$PATH""#]
    {
        assert!(env.contains(want), ".zshenv lacks {want:?}:\n{env}");
    }

    let status = Module.status(&ctx).unwrap();
    assert!(status.installed && status.configured && status.version == "go 1.25", "status = {status:?}");

    contract::validate_value("ServiceStatusResult", &status.service(&manifest())).unwrap();
}

#[test]
fn chosen_gopath_reaches_the_shell() {
    let fake = FakeSys::new();
    run(&context(&fake, json!({"go_versions": ["1.25"], "gopath": "/srv/go"})));

    let env = zshenv(&fake);
    assert!(
        env.contains(r#"export GOPATH="/srv/go""#) && env.contains(r#"export PATH="/srv/go/bin:$PATH""#),
        ".zshenv keeps the default GOPATH:\n{env}"
    );
}

#[test]
fn replay_on_an_installed_machine_changes_nothing() {
    let fake = FakeSys::new();
    let values = json!({"go_versions": ["1.25"]});
    run(&context(&fake, values.clone()));

    let mutations = fake.lock().mutations.len();
    let ctx = context(&fake, values);
    run(&ctx);

    for event in ctx.events() {
        assert_eq!(event.status, StepStatus::Skip, "replay: {}", event.step);
    }

    let state = fake.lock();
    assert_eq!(state.mutations.len(), mutations, "replay wrote to the machine: {:?}", &state.mutations[mutations..]);
}

#[test]
fn failed_step_reports_its_replay_command() {
    let fake = FakeSys::new();
    fake.lock().fail_program("curl", "curl: (6) Could not resolve host: mise.jdx.dev");
    let ctx = context(&fake, json!({"go_versions": ["1.25"]}));

    Module.install(&ctx).unwrap_err();

    let last = ctx.events().pop().unwrap();
    assert!(last.status == StepStatus::Fail && last.replay == format!("sudo pupitred install --only={ID}"), "unexpected event: {last:?}");
}
