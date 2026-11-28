use contract::StepStatus;
use modtest::{FakeSys, Options, new_context};
use modules::{Context, Module as _};
use serde_json::json;

use super::gradle::{MAX_HEAP_MB, MIN_HEAP_MB, heap_mb};
use super::manifest::manifest;
use super::module::{GRADLE_DIR, GRADLE_PATH};
use super::{ID, Module};
use crate::{mise, shell};

fn machine(total_kb: &str) -> FakeSys {
    let fake = FakeSys::new();
    let meminfo = format!("MemTotal:       {total_kb} kB\nMemFree:          200000 kB\n");
    fake.lock().files.insert("/proc/meminfo".into(), meminfo.into_bytes());

    fake
}

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(json!({"java_versions": ["21"]})), ..Options::default() })
}

fn run(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn text(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

#[test]
fn install_temurin_and_size_the_daemon() {
    let fake = machine("4015000");
    let ctx = context(&fake);

    run(&ctx);

    let commands = fake.lock().commands().join("\n");
    for want in ["(dev) mise use -g -y java@temurin-21", "(dev) mise where java"] {
        assert!(commands.contains(want), "command {want:?} not run:\n{commands}");
    }

    let env = text(&fake, shell::ENV_PATH);
    for want in [
        "# >>> pupitre runtime.java >>>",
        r#"export PATH="$HOME/.local/share/mise/shims:$PATH""#,
        r#"export JAVA_HOME="$(mise where java 2>/dev/null)""#,
    ] {
        assert!(env.contains(want), ".zshenv lacks {want:?}:\n{env}");
    }

    let gradle = text(&fake, GRADLE_PATH);
    for want in [
        "# >>> pupitre runtime.java >>>",
        "org.gradle.daemon=true",
        "org.gradle.parallel=true",
        "org.gradle.caching=true",
        "org.gradle.jvmargs=-Xmx1960m -XX:MaxMetaspaceSize=512m",
    ] {
        assert!(gradle.contains(want), "gradle.properties lacks {want:?}:\n{gradle}");
    }

    let state = fake.lock();
    assert!(
        state.owners.get(GRADLE_PATH).map(String::as_str) == Some("dev:dev")
            && state.owners.get(GRADLE_DIR).map(String::as_str) == Some("dev:dev"),
        "owners = {:?}",
        state.owners
    );
    drop(state);

    let status = Module.status(&ctx).unwrap();
    assert!(status.installed && status.configured && status.version == "java temurin-21", "status = {status:?}");

    contract::validate_value("ServiceStatusResult", &status.service(&manifest())).unwrap();
}

#[test]
fn replay_on_an_installed_machine_changes_nothing() {
    let fake = machine("4015000");
    run(&context(&fake));

    let mutations = fake.lock().mutations.len();
    let ctx = context(&fake);
    run(&ctx);

    for event in ctx.events() {
        assert_eq!(event.status, StepStatus::Skip, "replay: {}", event.step);
    }

    let state = fake.lock();
    assert_eq!(state.mutations.len(), mutations, "replay wrote to the machine: {:?}", &state.mutations[mutations..]);
}

#[test]
fn heap_follows_the_machine() {
    for (total_kb, heap) in [("1015000", MIN_HEAP_MB), ("4015000", 1960), ("16318000", MAX_HEAP_MB)] {
        let fake = machine(total_kb);

        assert_eq!(heap_mb(&context(&fake)), heap, "{total_kb} kB");
    }
}

#[test]
fn missing_java_home_warns_without_failing() {
    let fake = machine("4015000");
    let mut state = fake.lock();
    state.files.insert(mise::PATH.into(), b"mise\n".to_vec());
    state.tools.insert("java".into(), "temurin-21".into());
    state.fail_program("mise", "mise: command not found");
    drop(state);

    let ctx = context(&fake);
    Module.configure(&ctx).unwrap();

    assert!(!text(&fake, shell::ENV_PATH).contains("JAVA_HOME"), "no JAVA_HOME may be written when mise cannot resolve it");

    let output = ctx.output().join("\n");
    assert!(output.contains("! JAVA_HOME was not found"), "no warning in output:\n{output}");
}

#[test]
fn failed_install_reports_replay() {
    let fake = machine("4015000");
    fake.lock().fail_program("curl", "curl: (7) Failed to connect to mise.jdx.dev port 443");
    let ctx = context(&fake);

    let refused = Module.install(&ctx).unwrap_err();
    assert!(refused.to_string().contains("runtime.java · install-mise"), "unexpected error: {refused}");

    let last = ctx.events().pop().unwrap();
    assert!(last.status == StepStatus::Fail && last.replay == format!("sudo pupitred install --only={ID}"), "unexpected event: {last:?}");
}

#[test]
fn uninstall_keeps_the_client_gradle_settings() {
    let fake = machine("4015000");
    run(&context(&fake));

    let mut state = fake.lock();
    let gradle = [b"org.gradle.console=rich\n".to_vec(), state.files.get(GRADLE_PATH).cloned().unwrap_or_default()].concat();
    state.files.insert(GRADLE_PATH.into(), gradle);
    drop(state);

    let ctx = context(&fake);
    Module.uninstall(&ctx).unwrap();

    let gradle = text(&fake, GRADLE_PATH);
    assert!(!gradle.contains("jvmargs") && gradle.contains("org.gradle.console=rich"), "gradle.properties = {gradle:?}");
    assert!(!fake.lock().tools.contains_key("java"), "java still installed");
    assert!(mise::present(&ctx), "mise must stay for the other runtimes");
}
