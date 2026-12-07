use std::collections::BTreeMap;

use gocompat::json::Value;
use modtest::{FakeSys, Options, UnitState, new_context};
use modules::{Context, Module as _};
use runtime::mise;
use serde_json::json;

use super::manifest::manifest;
use super::module::{CLI, CONFIG_DIR, CONFIG_PATH, ENV_PATH, ENV_PREFIX, UNIT_PATH, node_supported};
use super::{ID, Module, PORT, UNIT};
use crate::agents::SKILLS_DIR;
use crate::testing::{every_step_skipped, laid, present, step_error, text, untouched_by};

const OPENAI_KEY: &str = "sk-openai-s3cret-de-test";
const ANTHROPIC_KEY: &str = "sk-ant-s3cret-de-test";

fn secrets() -> BTreeMap<String, String> {
    modtest::secrets(&[("providers.0", &format!("openai:{OPENAI_KEY}")), ("providers.1", &format!("anthropic:{ANTHROPIC_KEY}"))])
}

fn context_with(fake: &FakeSys, values: Value, secrets: BTreeMap<String, String>) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(values), secrets, ..Options::default() })
}

fn context(fake: &FakeSys, values: Value) -> Context {
    context_with(fake, values, secrets())
}

fn machine() -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().files.insert(mise::PATH.into(), b"mise".to_vec());
    fake.lock().tools.insert("node".into(), "24.16.0".into());

    fake
}

fn run(fake: &FakeSys, values: Value) -> Context {
    let ctx = context(fake, values);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    ctx
}

fn tool(fake: &FakeSys) -> String {
    fake.lock().tools.get(CLI.tool).cloned().unwrap_or_default()
}

fn active(fake: &FakeSys) -> bool {
    fake.lock().units.get(UNIT) == Some(&UnitState::Active)
}

#[test]
fn first_install_lays_down_the_gateway_the_providers_and_the_skills() {
    let fake = machine();

    let ctx = run(&fake, json!({"always_on": true}));

    assert!(!tool(&fake).is_empty(), "the CLI must be installed by mise");

    let providers_file = text(&fake, ENV_PATH);
    assert!(
        providers_file.contains(&format!("OPENAI_API_KEY={OPENAI_KEY}"))
            && providers_file.contains(&format!("ANTHROPIC_API_KEY={ANTHROPIC_KEY}"))
            && fake.lock().modes.get(ENV_PATH) == Some(&0o600),
        "the gateway reads the vendors' own variables from a private file: {providers_file:?}"
    );

    assert_eq!(fake.lock().env_value("OPENCLAW_OPENAI_API_KEY"), OPENAI_KEY, "root's file keeps the keys under the module's prefix");

    let unit = text(&fake, UNIT_PATH);
    for want in ["gateway --port 18789", "User=dev", &format!("EnvironmentFile={ENV_PATH}"), mise::SHIMS_DIR] {
        assert!(unit.contains(want), "the unit lacks {want:?}:\n{unit}");
    }

    assert!(active(&fake), "the gateway must be enabled");

    assert!(
        laid(&fake, &format!("{CONFIG_DIR}/skills/ppt-server-dev/SKILL.md")) && laid(&fake, &format!("{SKILLS_DIR}/ppt-ship/SKILL.md")),
        "the skills must be laid down in both folders"
    );
    assert!(!present(&fake, &format!("{CONFIG_DIR}/AGENTS.md")), "OpenClaw writes its own AGENTS.md in its workspace; the module must not");

    let owner = fake.lock().owners.get(CONFIG_PATH).cloned().unwrap_or_default();
    assert!(
        text(&fake, CONFIG_PATH).contains(r#""mode":"local""#) && owner == "dev:dev",
        "an unconfigured gateway refuses to start: the seed must be there, dev's: {:?} {owner:?}",
        text(&fake, CONFIG_PATH)
    );

    for line in ctx.output() {
        assert!(!line.contains(OPENAI_KEY) && !line.contains(ANTHROPIC_KEY), "a key leaked into the journal: {line}");
    }

    let status = Module.status(&context(&fake, json!({"always_on": true}))).unwrap();
    assert!(status.installed && status.configured && status.unit == UNIT && status.port == PORT, "status = {status:?}");
}

#[test]
fn a_config_the_client_holds_is_never_touched() {
    let fake = machine();
    fake.lock().files.insert(CONFIG_PATH.into(), br#"{"gateway":{"mode":"local"},"channels":{"telegram":{"botToken":"x"}}}"#.to_vec());

    run(&fake, json!({"always_on": true}));

    assert!(text(&fake, CONFIG_PATH).contains("telegram"), "the client's configuration must stay as it is");
}

#[test]
fn without_always_on_the_gateway_is_a_command() {
    let fake = machine();

    run(&fake, json!({"always_on": false}));

    assert!(!present(&fake, UNIT_PATH) && !active(&fake), "no unit without always on");
}

#[test]
fn a_rotated_provider_key_restarts_the_gateway() {
    let fake = machine();
    run(&fake, json!({"always_on": true}));
    fake.lock().restarts.clear();

    let rotated = modtest::secrets(&[("providers.0", "openai:sk-rotated"), ("providers.1", &format!("anthropic:{ANTHROPIC_KEY}"))]);
    Module.configure(&context_with(&fake, json!({"always_on": true}), rotated)).unwrap();

    let restarts = fake.lock().restarts.get(UNIT).copied().unwrap_or_default();
    assert!(
        restarts == 1 && text(&fake, ENV_PATH).contains("sk-rotated"),
        "the gateway must restart on the new key: restarts={restarts}\n{}",
        text(&fake, ENV_PATH)
    );
}

#[test]
fn replay_mutates_nothing() {
    let fake = machine();
    run(&fake, json!({"always_on": true}));

    let ctx = untouched_by(&fake, || run(&fake, json!({"always_on": true})));

    every_step_skipped(&ctx);
}

#[test]
fn a_node_openclaw_refuses_fails_before_mise_spends_a_minute() {
    for (version, accepted) in
        [("22.11.0", false), ("24.15.9", false), ("24.16.0", true), ("25.0.0", false), ("26.1.0", true), ("27.0.0", true), ("", false)]
    {
        assert_eq!(node_supported(version), accepted, "node {version:?}");
    }

    let fake = FakeSys::new();
    fake.lock().files.insert(mise::PATH.into(), b"mise".to_vec());
    fake.lock().tools.insert("node".into(), "22.11.0".into());

    let refused = Module.install(&context(&fake, json!({}))).unwrap_err();
    assert!(step_error(&refused).step == "check-node" && refused.to_string().contains("Node 24"), "unexpected error: {refused}");

    assert!(tool(&fake).is_empty(), "nothing must be installed on a Node OpenClaw refuses");
}

#[test]
fn uninstall_keeps_the_workspace_and_forgets_the_keys() {
    let fake = machine();
    run(&fake, json!({"always_on": true}));
    fake.lock().files.insert(CONFIG_PATH.into(), b"{}".to_vec());

    Module.uninstall(&context(&fake, json!({}))).unwrap();

    assert!(
        tool(&fake).is_empty() && fake.lock().env_value("OPENCLAW_OPENAI_API_KEY").is_empty() && !active(&fake),
        "the CLI, the keys and the unit must go"
    );

    for gone in [ENV_PATH, UNIT_PATH] {
        assert!(!present(&fake, gone), "{gone} must go");
    }

    assert!(present(&fake, CONFIG_PATH), "~/.openclaw is the client's");
}

#[test]
fn failed_install_carries_its_replay_command() {
    let fake = machine();
    fake.lock().fail_program("mise", "mise: npm backend unavailable");

    let refused = Module.install(&context(&fake, json!({}))).unwrap_err();
    assert_eq!(step_error(&refused).replay, format!("sudo pupitred install --only={ID}"));
}

#[test]
fn a_withdrawn_provider_is_forgotten_everywhere() {
    let fake = machine();
    run(&fake, json!({"always_on": false}));

    let ctx = context_with(&fake, json!({"always_on": false}), modtest::secrets(&[("providers.0", &format!("anthropic:{ANTHROPIC_KEY}"))]));
    Module.configure(&ctx).unwrap();

    assert!(
        fake.lock().env_value(&format!("{ENV_PREFIX}OPENAI_API_KEY")).is_empty() && !text(&fake, ENV_PATH).contains(OPENAI_KEY),
        "the openai key must be gone: env {} / {}",
        text(&fake, "/etc/pupitre/env"),
        text(&fake, ENV_PATH)
    );

    assert_eq!(fake.lock().env_value(&format!("{ENV_PREFIX}ANTHROPIC_API_KEY")), ANTHROPIC_KEY, "the provider kept must keep its key");

    let status = Module.status(&ctx).unwrap();
    assert!(
        !status.credentials.contains_key(&format!("{ENV_PREFIX}OPENAI_API_KEY")),
        "the status still names the withdrawn provider: {:?}",
        status.credentials
    );
}
