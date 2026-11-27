use std::collections::BTreeMap;

use contract::StepStatus;
use modtest::{FakeSys, Options as ModOptions, UnitState, new_context};
use modules::{Context, Module as _};
use serde_json::json;

use super::manifest::manifest;
use super::{HardenResult, Module, Options};

mod harden;
mod links;
mod module;
mod ports;
mod sudo;

type Case = (&'static str, fn(&FakeSys));

const DEV_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILykUfO8a7qKBQHbW/KSfnaTtl1nAJxVpOzifJBri1Hl jordan@laptop";
const AUTHORIZED_KEYS_PATH: &str = "/home/dev/.ssh/authorized_keys";

fn context(fake: &FakeSys, options: Options) -> Context {
    let values = modtest::values(json!({"ssh_443": options.ssh_443, "keep_root": options.keep_root}));

    new_context(fake, ModOptions { manifest: manifest(), values, ..ModOptions::default() })
}

fn run(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn statuses(ctx: &Context) -> BTreeMap<String, StepStatus> {
    ctx.events().into_iter().map(|event| (event.step, event.status)).collect()
}

fn hardened_machine() -> FakeSys {
    machine(Options::default())
}

fn machine(options: Options) -> FakeSys {
    let fake = FakeSys::new();
    let mut state = fake.lock();
    state.users.insert("dev".into(), "/home/dev".into());
    state.units.insert("ssh".into(), UnitState::Active);
    state.files.insert(AUTHORIZED_KEYS_PATH.into(), format!("{DEV_KEY}\n").into_bytes());
    drop(state);

    run(&context(&fake, options));

    fake
}

/// The result and each step as "name=status", the result checked against the contract.
fn events(fake: &FakeSys, options: Options) -> (HardenResult, Vec<String>) {
    let ctx = context(fake, options);
    let result = super::harden(&ctx);

    let steps = ctx.events().into_iter().map(|event| format!("{}={}", event.step, status_name(event.status))).collect();

    contract::validate_value("HardenResult", &result).unwrap();

    (result, steps)
}

fn status_name(status: StepStatus) -> &'static str {
    match status {
        StepStatus::Start => "start",
        StepStatus::Ok => "ok",
        StepStatus::Skip => "skip",
        StepStatus::Fail => "fail",
    }
}

fn text(fake: &FakeSys, path: &str) -> Option<String> {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned())
}

fn mutations(fake: &FakeSys) -> usize {
    fake.lock().mutations.len()
}

fn mutations_since(fake: &FakeSys, from: usize) -> Vec<String> {
    fake.lock().mutations[from..].to_vec()
}

fn restarts(fake: &FakeSys, unit: &str) -> usize {
    fake.lock().restarts.get(unit).copied().unwrap_or_default()
}

fn commands(fake: &FakeSys) -> String {
    fake.lock().commands().join("\n")
}

fn rules(fake: &FakeSys) -> String {
    fake.lock().firewall.rules.join(",")
}
