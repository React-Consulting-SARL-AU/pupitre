use std::collections::BTreeMap;

use contract::StepStatus;
use gocompat::json::Value;
use modtest::{FakeSys, Options, new_context};
use modules::{Context, Module as _};
use serde_json::json;

use super::manifest::manifest;
use super::module::{INI_DIR, INI_PATH};
use super::{ID, Module};
use crate::shell;

fn values() -> Value {
    json!({"php_versions": ["8.4"], "composer": true})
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

fn text(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

#[test]
fn install_brings_the_headers_then_php_and_composer() {
    let fake = FakeSys::new();
    let ctx = context(&fake, values());

    run(&ctx);

    let commands = fake.lock().commands().join("\n");
    for want in ["libgd-dev", "libonig-dev", "(dev) mise use -g -y php@8.4", "(dev) composer --version"] {
        assert!(commands.contains(want), "command {want:?} not run:\n{commands}");
    }
    assert!(!commands.contains("composer@latest"), "mise no longer carries composer; it must not be traded:\n{commands}");

    let ini = text(&fake, INI_PATH);
    assert!(ini.contains("memory_limit = 512M"), "php.ini = {ini:?}");

    let env = text(&fake, shell::ENV_PATH);
    assert!(env.contains(&format!(r#"export PHP_INI_SCAN_DIR=":{INI_DIR}""#)), ".zshenv does not point PHP at the file:\n{env}");

    let status = Module.status(&ctx).unwrap();
    assert!(status.installed && status.version == "php 8.4", "status = {status:?}");

    contract::validate_value("ServiceStatusResult", &status.service(&manifest())).unwrap();
}

#[test]
fn composer_is_skipped_when_not_asked_for() {
    let fake = FakeSys::new();
    let ctx = context(&fake, json!({"php_versions": ["8.3"], "composer": false, "memory_limit": "1G"}));

    run(&ctx);

    assert_eq!(statuses(&ctx)["install-composer"], StepStatus::Skip, "steps = {:?}", statuses(&ctx));

    let ini = text(&fake, INI_PATH);
    assert!(ini.contains("memory_limit = 1G"), "php.ini ignores the chosen limit: {ini:?}");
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
    fake.lock().fail_package("libonig-dev", "E: Unable to locate package libonig-dev");
    let ctx = context(&fake, values());

    Module.install(&ctx).unwrap_err();

    let last = ctx.events().pop().unwrap();
    assert!(last.status == StepStatus::Fail && last.replay == format!("sudo pupitred install --only={ID}"), "unexpected event: {last:?}");
}

#[test]
fn a_memory_limit_with_a_b_suffix_is_written_the_way_php_reads_it() {
    let fake = FakeSys::new();
    let ctx = context(&fake, json!({"php_versions": ["8.4"], "composer": false, "memory_limit": "512MB"}));

    run(&ctx);

    let ini = text(&fake, INI_PATH);
    assert!(ini.contains("memory_limit = 512M\n"), "php.ini = {ini:?}");

    let output = ctx.output().join("\n");
    assert!(output.contains("! memory_limit 512MB written as 512M"), "the rewrite must be said:\n{output}");

    let plain = context(&fake, json!({"php_versions": ["8.4"], "composer": false, "memory_limit": "1G"}));
    run(&plain);

    assert!(!plain.output().join("\n").contains("! memory_limit"), "a value PHP reads as it is needs no word");
}

#[test]
fn the_ini_folder_belongs_to_dev_all_the_way_down() {
    let fake = FakeSys::new();
    let config = format!("{}/.config", shell::HOME);
    let mut state = fake.lock();
    state.dirs.insert(config.clone());
    state.owners.insert(config.clone(), "dev:dev".into());
    drop(state);

    run(&context(&fake, values()));

    let state = fake.lock();
    for dir in [format!("{config}/php"), INI_DIR.into()] {
        assert_eq!(state.owners.get(&dir).map(String::as_str), Some("dev:dev"), "{dir}");
    }
    assert_eq!(state.owners.get(&config).map(String::as_str), Some("dev:dev"), "what was dev's stays dev's");
}
