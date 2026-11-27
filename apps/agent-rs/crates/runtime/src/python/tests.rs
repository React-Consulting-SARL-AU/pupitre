use std::collections::BTreeMap;

use contract::{ServiceState, StepStatus};
use modtest::{FakeSys, Options, new_context};
use modules::{Context, Module as _};
use serde_json::json;

use super::manifest::manifest;
use super::{ID, Module};
use crate::{mise, shell};

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(json!({"python_versions": ["3.12"]})), ..Options::default() })
}

fn run(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn statuses(ctx: &Context) -> BTreeMap<String, StepStatus> {
    ctx.events().into_iter().map(|event| (event.step, event.status)).collect()
}

fn zshenv(fake: &FakeSys) -> String {
    fake.lock().files.get(shell::ENV_PATH).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

#[test]
fn install_uv_then_python() {
    let fake = FakeSys::new();
    let ctx = context(&fake);

    run(&ctx);

    let commands = fake.lock().commands().join("\n");
    for want in ["(dev) mise use -g -y uv@latest", "(dev) mise use -g -y python@3.12"] {
        assert!(commands.contains(want), "command {want:?} not run:\n{commands}");
    }

    let env = zshenv(&fake);
    for want in [
        "# >>> pupitre runtime.python >>>",
        r#"export PATH="$HOME/.local/share/mise/shims:$PATH""#,
        "export UV_PYTHON_PREFERENCE=system",
        "# <<< pupitre runtime.python <<<",
    ] {
        assert!(env.contains(want), ".zshenv lacks {want:?}:\n{env}");
    }

    let status = Module.status(&ctx).unwrap();
    assert!(status.installed && status.configured && status.state == ServiceState::Running, "status = {status:?}");
    assert_eq!(status.version, "python 3.12 · uv latest");

    contract::validate_value("ServiceStatusResult", &status.service(&manifest())).unwrap();
}

#[test]
fn replay_on_an_installed_machine_changes_nothing() {
    let fake = FakeSys::new();
    run(&context(&fake));

    let mutations = fake.lock().mutations.len();
    let ctx = context(&fake);
    run(&ctx);

    for (step, status) in statuses(&ctx) {
        assert_eq!(status, StepStatus::Skip, "replay: {step}");
    }

    let state = fake.lock();
    assert_eq!(state.mutations.len(), mutations, "replay wrote to the machine: {:?}", &state.mutations[mutations..]);
}

#[test]
fn another_python_major_is_installed_alongside() {
    let fake = FakeSys::new();
    let mut state = fake.lock();
    state.files.insert(mise::PATH.into(), b"mise\n".to_vec());
    state.tools.insert("python".into(), "3.11.9".into());
    state.tools.insert("uv".into(), "0.5.11".into());
    drop(state);

    let ctx = context(&fake);
    run(&ctx);

    let steps = statuses(&ctx);
    assert!(
        steps["install-uv"] == StepStatus::Skip
            && steps["install-python-3.12"] == StepStatus::Ok
            && steps["prune-python"] == StepStatus::Ok,
        "steps = {steps:?}"
    );

    let state = fake.lock();
    assert!(
        state.tools.get("python").map(String::as_str) == Some("3.12")
            && state.versions.get("python").map(|held| held.join(",")).as_deref() == Some("3.12"),
        "a major nobody asked for goes: tools = {:?}, versions = {:?}",
        state.tools,
        state.versions
    );
}

#[test]
fn failed_install_reports_replay() {
    let fake = FakeSys::new();
    fake.lock().fail_program("curl", "curl: (7) Failed to connect to mise.jdx.dev port 443");
    let ctx = context(&fake);

    let refused = Module.install(&ctx).unwrap_err();
    assert!(refused.to_string().contains("runtime.python · install-mise"), "unexpected error: {refused}");

    let last = ctx.events().pop().unwrap();
    assert!(last.status == StepStatus::Fail && last.replay == format!("sudo pupitred install --only={ID}"), "unexpected event: {last:?}");
}

#[test]
fn uninstall_leaves_mise_and_the_other_blocks() {
    let fake = FakeSys::new();
    run(&context(&fake));

    let node = b"# >>> pupitre runtime.node >>>\nexport COREPACK_ENABLE_DOWNLOAD_PROMPT=0\n# <<< pupitre runtime.node <<<\n".to_vec();
    let mut state = fake.lock();
    let env = [node, state.files.get(shell::ENV_PATH).cloned().unwrap_or_default()].concat();
    state.files.insert(shell::ENV_PATH.into(), env);
    state.tools.insert("node".into(), "22".into());
    drop(state);

    let ctx = context(&fake);
    Module.uninstall(&ctx).unwrap();

    let state = fake.lock();
    for tool in ["python", "uv"] {
        assert!(!state.tools.contains_key(tool) && state.versions.get(tool).is_none_or(Vec::is_empty), "{tool} still installed");
    }
    assert_eq!(state.tools.get("node").map(String::as_str), Some("22"), "uninstall must keep the other runtimes");
    drop(state);

    assert!(mise::present(&ctx), "uninstall must keep mise");

    let env = zshenv(&fake);
    assert!(!env.contains(ID) && env.contains("runtime.node"), ".zshenv = {env:?}");
}
