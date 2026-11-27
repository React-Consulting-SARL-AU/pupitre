use std::collections::BTreeMap;

use contract::{ServiceState, StepStatus};
use gocompat::json::Value;
use modtest::{FakeSys, MISE_VERSION, Options, new_context};
use modules::{Context, Module as _};
use serde_json::json;

use super::manifest::manifest;
use super::{ID, Module};
use crate::{mise, shell};

fn everything() -> Value {
    json!({"node_versions": ["22", "24"], "bun": true, "pnpm": true, "yarn": true})
}

fn context(fake: &FakeSys, values: Value) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(values), ..Options::default() })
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

fn zshenv(fake: &FakeSys) -> String {
    fake.lock().files.get(shell::ENV_PATH).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

fn tool(fake: &FakeSys, spec: &str) -> Option<String> {
    fake.lock().tools.get(spec).cloned()
}

fn versions(fake: &FakeSys, tool: &str) -> String {
    fake.lock().versions.get(tool).map(|held| held.join(",")).unwrap_or_default()
}

#[test]
fn install_on_a_machine_without_mise() {
    let fake = FakeSys::new();
    let ctx = context(&fake, everything());

    run(&ctx);

    let commands = commands(&fake);
    let release = format!("https://github.com/jdx/mise/releases/download/v{MISE_VERSION}");

    for want in [
        sys::curl_text(&["https://mise.jdx.dev/VERSION"]).join(" "),
        sys::curl_text(&[format!("{release}/SHASUMS256.txt")]).join(" "),
        sys::curl_file("/var/lib/pupitre/downloads/mise", &format!("{release}/mise-v{MISE_VERSION}-linux-")).join(" "),
        "sha256sum /var/lib/pupitre/downloads/mise".into(),
        "(dev) mise install -y node@24".into(),
        "(dev) mise install -y node@22".into(),
        "(dev) mise use -g -y node@24".into(),
        "(dev) mise use -g -y bun@latest".into(),
        "(dev) mise use -g -y npm:pnpm@latest".into(),
        "(dev) mise use -g -y npm:yarn@latest".into(),
        "(dev) corepack enable pnpm yarn".into(),
    ] {
        assert!(commands.contains(&want), "command {want:?} not run:\n{commands}");
    }

    assert_eq!(tool(&fake, "node").as_deref(), Some("24"));
    assert_eq!(versions(&fake, "node"), "24,22");
    for spec in ["bun", "npm:pnpm", "npm:yarn"] {
        assert_eq!(tool(&fake, spec).as_deref(), Some("latest"), "{spec}");
    }

    let state = fake.lock();
    assert_eq!(state.owners.get(shell::ENV_PATH).map(String::as_str), Some("dev:dev"));
    assert_eq!(state.owners.get(mise::PATH).map(String::as_str), Some("dev:dev"));
    assert_eq!(state.modes.get(mise::PATH), Some(&0o755));
    assert!(
        !state.files.contains_key("/var/lib/pupitre/downloads/mise") && !commands.contains("(dev) curl"),
        "mise is fetched by root into its staging folder and removed once installed; nothing is downloaded as dev"
    );
    drop(state);

    let env = zshenv(&fake);
    for want in [
        "# >>> pupitre runtime.node >>>",
        r#"export PATH="$HOME/.local/bin:$PATH""#,
        r#"export PATH="$HOME/.local/share/mise/shims:$PATH""#,
        r#"export PATH="$HOME/.bun/bin:$PATH""#,
        "export COREPACK_ENABLE_DOWNLOAD_PROMPT=0",
        "export MISE_NPM_PACKAGE_MANAGER=npm",
        "# <<< pupitre runtime.node <<<",
    ] {
        assert!(env.contains(want), ".zshenv lacks {want:?}:\n{env}");
    }

    for (step, status) in statuses(&ctx) {
        assert_ne!(status, StepStatus::Fail, "step {step} failed");
    }

    let status = Module.status(&ctx).unwrap();
    assert!(status.installed && status.configured && status.state == ServiceState::Running, "status = {status:?}");
    assert_eq!(status.version, "node 22 · 24 · bun latest · pnpm latest · yarn latest");
    assert_eq!(status.versions, ["24", "22"]);

    contract::validate_value("ServiceStatusResult", &status.service(&manifest())).unwrap();
}

#[test]
fn replay_on_an_installed_machine_changes_nothing() {
    let fake = FakeSys::new();
    run(&context(&fake, everything()));

    let mutations = fake.lock().mutations.len();
    let ctx = context(&fake, everything());
    run(&ctx);

    for (step, status) in statuses(&ctx) {
        assert_eq!(status, StepStatus::Skip, "replay: {step}");
    }

    let state = fake.lock();
    assert_eq!(state.mutations.len(), mutations, "replay wrote to the machine: {:?}", &state.mutations[mutations..]);
}

#[test]
fn the_optional_managers_disabled_install_nothing() {
    let fake = FakeSys::new();
    let ctx = context(&fake, json!({"node_versions": ["22"], "bun": false, "pnpm": false, "yarn": false}));

    run(&ctx);

    for spec in ["bun", "npm:pnpm", "npm:yarn"] {
        assert!(tool(&fake, spec).is_none(), "{spec} must not be installed when its field is false");
    }

    let commands = commands(&fake);
    for forbidden in ["bun@", "pnpm@", "yarn@", "corepack"] {
        assert!(!commands.contains(forbidden), "command mentioning {forbidden:?} was run:\n{commands}");
    }

    let steps = statuses(&ctx);
    for step in ["install-bun", "install-pnpm", "install-yarn", "enable-corepack"] {
        assert_eq!(steps.get(step), Some(&StepStatus::Skip), "{step}");
    }

    let env = zshenv(&fake);
    assert!(!env.contains(".bun/bin"), ".zshenv must not carry the bun path when bun is off:\n{env}");
    assert!(env.contains("mise/shims") && env.contains("COREPACK_ENABLE_DOWNLOAD_PROMPT"), ".zshenv block is incoherent:\n{env}");
}

#[test]
fn yarn_alone_enables_corepack_for_yarn_alone() {
    let fake = FakeSys::new();
    run(&context(&fake, json!({"node_versions": ["22"], "bun": false, "pnpm": false, "yarn": true})));

    assert_eq!(tool(&fake, "npm:yarn").as_deref(), Some("latest"));

    let commands = commands(&fake);
    assert!(
        commands.contains("(dev) corepack enable yarn") && !commands.contains("corepack enable pnpm"),
        "corepack must be enabled for yarn alone:\n{commands}"
    );

    let defaulted = &manifest().fields[3];
    assert!(
        defaulted.key == "yarn" && defaulted.default == Some(Value::Bool(false)),
        "yarn must be offered off by default, got {defaulted:?}"
    );
}

#[test]
fn failed_download_reports_replay() {
    let fake = FakeSys::new();
    fake.lock().fail_program("curl", "curl: (7) Failed to connect to mise.jdx.dev port 443");
    let ctx = context(&fake, everything());

    let refused = Module.install(&ctx).unwrap_err();
    assert!(refused.to_string().contains("runtime.node · install-mise"), "unexpected error: {refused}");

    let last = ctx.events().pop().unwrap();
    assert!(last.status == StepStatus::Fail && last.replay == "sudo pupitred install --only=runtime.node", "unexpected event: {last:?}");
}

#[test]
fn silent_mise_fails_the_step() {
    let fake = FakeSys::new();
    fake.lock().files.insert(mise::PATH.into(), b"mise\n".to_vec());
    fake.lock().fail_program("mise", "");

    let refused = Module.install(&context(&fake, everything())).unwrap_err();
    assert!(refused.to_string().contains("install-node-24"), "unexpected error: {refused}");
}

#[test]
fn upgrade_follows_what_mise_reports() {
    let fake = FakeSys::new();
    run(&context(&fake, everything()));
    fake.lock().upgrades.insert("mise:node@22".into(), "22.14.0".into());
    fake.lock().upgrades.insert("mise:bun".into(), "1.3.0".into());

    let ctx = context(&fake, everything());
    Module.upgrade(&ctx).unwrap();

    let steps = statuses(&ctx);
    assert!(steps["upgrade-node"] == StepStatus::Ok && steps["upgrade-managers"] == StepStatus::Ok, "steps = {steps:?}");
    assert_eq!(versions(&fake, "node"), "24,22.14.0");
    assert_eq!(tool(&fake, "bun").as_deref(), Some("1.3.0"));

    let ctx = context(&fake, everything());
    Module.upgrade(&ctx).unwrap();

    let steps = statuses(&ctx);
    assert!(
        steps["upgrade-node"] == StepStatus::Skip && steps["upgrade-managers"] == StepStatus::Skip,
        "a second upgrade with nothing new must skip: {steps:?}"
    );
}

#[test]
fn uninstall_leaves_mise_and_the_other_blocks() {
    let fake = FakeSys::new();
    run(&context(&fake, everything()));

    let java = b"# >>> pupitre runtime.java >>>\nexport JAVA_HOME=\"/opt/java\"\n# <<< pupitre runtime.java <<<\n".to_vec();
    let mut state = fake.lock();
    let env = [java, state.files.get(shell::ENV_PATH).cloned().unwrap_or_default()].concat();
    state.files.insert(shell::ENV_PATH.into(), env);
    state.tools.insert("java".into(), "temurin-21".into());
    drop(state);

    let ctx = context(&fake, everything());
    Module.uninstall(&ctx).unwrap();

    for spec in ["bun", "npm:pnpm", "npm:yarn"] {
        assert!(tool(&fake, spec).is_none(), "{spec} still installed");
    }

    assert!(tool(&fake, "node").is_none() && versions(&fake, "node").is_empty(), "node still installed");
    assert!(tool(&fake, "java").as_deref() == Some("temurin-21") && mise::present(&ctx), "uninstall must keep mise and the other runtimes");

    let env = zshenv(&fake);
    assert!(!env.contains(ID) && env.contains("runtime.java"), ".zshenv = {env:?}");
}

#[test]
fn install_leaves_no_root_folder_in_home() {
    let fake = FakeSys::new();
    let mut state = fake.lock();
    state.users.insert(shell::USER.into(), shell::HOME.into());
    state.dirs.insert(shell::HOME.into());
    state.owners.insert(shell::HOME.into(), "dev:dev".into());
    drop(state);

    run(&context(&fake, everything()));

    let state = fake.lock();
    for dir in [format!("{}/.local", shell::HOME), mise::BIN_DIR.into(), format!("{}/.local/share", shell::HOME), mise::DATA_DIR.into()] {
        assert!(
            state.dirs.contains(&dir) && state.owners.get(&dir).map(String::as_str) == Some("dev:dev"),
            "{dir}: exists {}, owner {:?}",
            state.dirs.contains(&dir),
            state.owners.get(&dir)
        );
    }
}

#[test]
fn upgrade_without_managers_never_runs_a_bare_mise_upgrade() {
    let fake = FakeSys::new();
    let none = json!({"node_versions": ["24"], "bun": false, "pnpm": false, "yarn": false});
    run(&context(&fake, none.clone()));
    fake.lock().tools.insert("python".into(), "3.12".into());
    fake.lock().upgrades.insert("mise:python".into(), "3.13".into());

    let ctx = context(&fake, none);
    Module.upgrade(&ctx).unwrap();

    for command in fake.lock().commands() {
        assert!(!command.contains("mise upgrade"), "no manager installed, yet mise upgrade ran: {command}");
    }

    assert_eq!(tool(&fake, "python").as_deref(), Some("3.12"));
    assert_eq!(statuses(&ctx)["upgrade-managers"], StepStatus::Skip);
}

#[test]
fn a_new_default_node_refreshes_the_corepack_links() {
    let fake = FakeSys::new();
    run(&context(&fake, everything()));
    let enabled = fake.lock().commands().len();

    let only_22 = json!({"node_versions": ["22"], "bun": true, "pnpm": true, "yarn": true});
    let ctx = context(&fake, only_22.clone());
    run(&ctx);

    let later = fake.lock().commands()[enabled..].join("\n");
    assert!(
        later.contains("(dev) corepack enable pnpm yarn") && statuses(&ctx)["enable-corepack"] == StepStatus::Ok,
        "corepack must be enabled again under node 22: {:?}\n{later}",
        statuses(&ctx)
    );

    let again = context(&fake, only_22);
    run(&again);

    assert_eq!(statuses(&again)["enable-corepack"], StepStatus::Skip, "a replay on the same default must skip");
}

#[test]
fn the_manifest_is_one_the_registry_takes() {
    let mut registry = modules::Registry::new();
    crate::register(&mut registry);

    assert_eq!(registry.get(ID).map(|module| module.manifest().id), Some(ID.to_string()));
}
