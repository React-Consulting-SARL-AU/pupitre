use std::collections::BTreeMap;

use gocompat::json::Value;
use modtest::{FakeSys, Options, SECRET, UnitState, new_context};
use modules::{Context, Module as _};
use runtime::mise;
use serde_json::json;

use super::manifest::manifest;
use super::module::{CLI, ENV_PATH, ENV_PREFIX, UNIT_PATH};
use super::{ID, Module, UNIT};
use crate::testing::{every_step_skipped, laid, no_step_failed, step_error, text, untouched_by};

fn openai_key() -> String {
    format!("sk-openai-{SECRET}")
}

fn anthropic_key() -> String {
    format!("sk-ant-{SECRET}")
}

fn secrets() -> BTreeMap<String, String> {
    modtest::secrets(&[("providers.0", &format!("openai:{}", openai_key())), ("providers.1", &format!("anthropic:{}", anthropic_key()))])
}

fn context_with(fake: &FakeSys, values: Value, secrets: BTreeMap<String, String>) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(values), secrets, ..Options::default() })
}

fn context(fake: &FakeSys, values: Value) -> Context {
    context_with(fake, values, secrets())
}

fn install(fake: &FakeSys, values: Value) -> Context {
    let ctx = context(fake, values);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();
    no_step_failed(&ctx);

    ctx
}

fn tool(fake: &FakeSys) -> String {
    fake.lock().tools.get(CLI.tool).cloned().unwrap_or_default()
}

fn env_value(fake: &FakeSys, key: &str) -> String {
    fake.lock().env_value(key)
}

#[test]
fn first_install_writes_the_providers_and_leaves_the_service_out() {
    let fake = FakeSys::new();

    install(&fake, json!({"always_on": false}));

    assert!(!tool(&fake).is_empty(), "Hermes must be installed by mise");

    let written = text(&fake, ENV_PATH);
    for want in [format!("HERMES_ANTHROPIC_API_KEY={}", anthropic_key()), format!("HERMES_OPENAI_API_KEY={}", openai_key())] {
        assert!(written.contains(&want), "{ENV_PATH} must carry {want}:\n{written}");
    }

    assert_eq!(fake.lock().modes.get(ENV_PATH), Some(&0o600), "{ENV_PATH} must be 0600");
    assert_eq!(env_value(&fake, "HERMES_OPENAI_API_KEY"), openai_key(), "each provider key belongs in /etc/pupitre/env");
    assert!(!laid(&fake, UNIT_PATH), "without always_on there is no unit to write");
}

#[test]
fn always_on_enables_the_service() {
    let fake = FakeSys::new();

    install(&fake, json!({"always_on": true}));

    let unit = text(&fake, UNIT_PATH);
    assert!(
        unit.contains(&format!("EnvironmentFile={ENV_PATH}")) && unit.contains("User=dev"),
        "the unit must read the providers as dev:\n{unit}"
    );
    assert_eq!(fake.lock().units.get(UNIT), Some(&UnitState::Active), "the unit must be active");
}

#[test]
fn a_rotated_provider_key_restarts_the_service() {
    let fake = FakeSys::new();
    install(&fake, json!({"always_on": true}));
    fake.lock().restarts.clear();

    let rotated = modtest::secrets(&[("providers.0", "openai:sk-rotated"), ("providers.1", &format!("anthropic:{}", anthropic_key()))]);
    Module.configure(&context_with(&fake, json!({"always_on": true}), rotated)).unwrap();

    let restarts = fake.lock().restarts.get(UNIT).copied().unwrap_or_default();
    assert!(
        restarts == 1 && text(&fake, ENV_PATH).contains("sk-rotated"),
        "the service must restart on the new key: restarts={restarts}\n{}",
        text(&fake, ENV_PATH)
    );
}

#[test]
fn replay_mutates_nothing() {
    let fake = FakeSys::new();
    install(&fake, json!({"always_on": true}));

    let ctx = untouched_by(&fake, || install(&fake, json!({"always_on": true})));

    every_step_skipped(&ctx);
}

#[test]
fn provider_keys_never_leak() {
    let fake = FakeSys::new();
    let ctx = install(&fake, json!({"always_on": true}));
    let keys = [openai_key(), anthropic_key()];

    for line in ctx.output() {
        assert!(keys.iter().all(|key| !line.contains(key)), "a provider key reached the journal: {line}");
    }

    for event in ctx.events() {
        let rendered = format!("{}{}{}", event.module, event.step, event.replay);
        assert!(keys.iter().all(|key| !rendered.contains(key)), "a provider key reached an event: {event:?}");
    }

    let status = Module.status(&context(&fake, json!({"always_on": true}))).unwrap();

    for (label, value) in &status.credentials {
        assert!(
            !value.contains("sk-") && !label.contains("sk-"),
            "credentials name the env keys, never their values: {:?}",
            status.credentials
        );
    }

    assert_eq!(
        status.credentials.get("HERMES_OPENAI_API_KEY").map(String::as_str),
        Some("HERMES_OPENAI_API_KEY"),
        "the env keys must be reported"
    );
}

#[test]
fn the_manifest_holds_each_provider_to_its_shape() {
    let providers = manifest().fields.into_iter().find(|field| field.key == "providers").unwrap_or_default();
    assert!(!providers.pattern.is_empty(), "providers pattern is empty");

    let shape = gocompat::regex::compile(&providers.pattern).unwrap();

    for (entry, accepted) in
        [("openai:sk-abc", true), ("Anthropic:key with spaces", true), ("sans-separateur", false), (":nokey", false), ("novalue:", false)]
    {
        assert_eq!(shape.is_match(entry), accepted, "{entry:?}");
    }
}

#[test]
fn uninstall_forgets_the_providers_and_the_service() {
    let fake = FakeSys::new();
    install(&fake, json!({"always_on": true}));

    Module.uninstall(&context(&fake, json!({"always_on": true}))).unwrap();

    assert!(!laid(&fake, UNIT_PATH) && !laid(&fake, ENV_PATH), "the unit and the providers file must go");
    assert!(env_value(&fake, "HERMES_OPENAI_API_KEY").is_empty() && tool(&fake).is_empty(), "the env keys and the CLI must go");
}

#[test]
fn failed_install_carries_its_replay_command() {
    let fake = FakeSys::new();
    fake.lock().files.insert(mise::PATH.into(), b"mise".to_vec());
    fake.lock().fail_program("mise", "mise: pipx backend unavailable");

    let refused = Module.install(&context(&fake, Value::Null)).unwrap_err();
    assert_eq!(step_error(&refused).replay, format!("sudo pupitred install --only={ID}"));
}

#[test]
fn a_withdrawn_provider_is_forgotten_everywhere() {
    let fake = FakeSys::new();
    install(&fake, json!({"always_on": false}));

    let ctx =
        context_with(&fake, json!({"always_on": false}), modtest::secrets(&[("providers.0", &format!("anthropic:{}", anthropic_key()))]));
    Module.configure(&ctx).unwrap();

    assert!(
        env_value(&fake, &format!("{ENV_PREFIX}OPENAI_API_KEY")).is_empty() && !text(&fake, ENV_PATH).contains(&openai_key()),
        "the openai key must be gone: env {} / {}",
        text(&fake, "/etc/pupitre/env"),
        text(&fake, ENV_PATH)
    );

    assert_eq!(env_value(&fake, &format!("{ENV_PREFIX}ANTHROPIC_API_KEY")), anthropic_key(), "the provider kept must keep its key");

    let status = Module.status(&ctx).unwrap();
    assert!(
        !status.credentials.contains_key(&format!("{ENV_PREFIX}OPENAI_API_KEY")),
        "the status still names the withdrawn provider: {:?}",
        status.credentials
    );
}
