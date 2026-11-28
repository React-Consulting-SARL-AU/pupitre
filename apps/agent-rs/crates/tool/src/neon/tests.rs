use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use contract::{Login, LoginState, PROBLEM_REQUIRED, StepStatus};
use gocompat::json::Value;
use modtest::{DOWNLOADED, FakeSys, Options, digest, new_context, secrets};
use modules::download::DIR;
use modules::{Account, Context, Module as _};
use runtime::shell;
use sys::env;
use time::Duration;

use super::manifest::manifest;
use super::module::{KEY_KEY, KEY_PREFIX, known, node_arch};
use super::{BINARY_PATH, ID, LINK_PATH, Module};
use crate::testing::{Machine as _, last_call, present, text};

const KEY: &str = "napi_s3cret-de-test";

/// The version cache is the process's, as Go's package variable is; tests that read it take turns.
static SERIAL: Mutex<()> = Mutex::new(());

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), secrets: secrets(&[("api_key", KEY)]), ..Options::default() })
}

fn published(fake: &FakeSys, version: &str) {
    let mut state = fake.lock();
    let arch = node_arch();

    state.answer(
        "-w %{redirect_url} https://github.com/neondatabase/neonctl/releases/latest/download/neonctl-linux-",
        &format!("https://github.com/neondatabase/neonctl/releases/download/v{version}/neonctl-linux-{arch}"),
    );
    state.answer(
        &format!("api.github.com/repos/neondatabase/neonctl/releases/tags/v{version}"),
        &format!(r#"{{"assets":[{{"name":"neonctl-linux-{arch}","digest":"sha256:{}"}}]}}"#, digest(DOWNLOADED)),
    );
}

/// Every fake machine has the same binary stamp, so the version cache must not carry over between tests.
fn machine() -> (FakeSys, MutexGuard<'static, ()>) {
    let serial = SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    known().stamp.clear();

    let fake = FakeSys::new();
    fake.lock().answer("neon --version", "2.27.0\n");
    published(&fake, "2.27.0");

    (fake, serial)
}

fn run(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn statuses(ctx: &Context) -> BTreeMap<String, StepStatus> {
    ctx.events().into_iter().map(|event| (event.step, event.status)).collect()
}

#[test]
fn the_cli_lands_and_the_key_is_stored() {
    let (fake, _serial) = machine();
    let ctx = context(&fake);

    run(&ctx);

    let commands = fake.commands().join("\n");
    assert!(commands.contains("neonctl-linux-"), "the CLI was never downloaded:\n{commands}");

    assert!(present(&fake, BINARY_PATH), "no binary at {BINARY_PATH}");
    assert_eq!(fake.env_value(KEY_KEY), KEY);

    let links = fake.lock().links.clone();
    assert_eq!(links.get(LINK_PATH).map(String::as_str), Some(BINARY_PATH), "neonctl must answer too: {links:?}");

    let status = Module.status(&ctx).unwrap();
    assert!(status.installed && status.configured && status.version == "2.27.0", "status = {status:?}");

    contract::validate_value("ServiceStatusResult", &status.service(&manifest())).unwrap();
}

fn version_asked(fake: &FakeSys) -> usize {
    fake.commands().iter().filter(|command| *command == &format!("{BINARY_PATH} --version")).count()
}

#[test]
fn the_version_is_asked_once_per_binary() {
    let (fake, _serial) = machine();
    run(&context(&fake));
    let asked = version_asked(&fake);

    for _ in 0..3 {
        let status = Module.status(&context(&fake)).unwrap();
        assert_eq!(status.version, "2.27.0", "status = {status:?}");
    }

    assert_eq!(version_asked(&fake), asked + 1, "the CLI was started {} times for its version", version_asked(&fake) - asked);

    {
        let mut state = fake.lock();
        let later = state.now + Duration::hours(1);
        state.times.insert(BINARY_PATH.into(), later);
        state.answer("neon --version", "2.28.0\n");
    }

    let status = Module.status(&context(&fake)).unwrap();
    assert_eq!(status.version, "2.28.0", "a replaced binary must be asked again: {status:?}");
}

#[test]
fn no_step_talks_to_the_neon_console() {
    let (fake, _serial) = machine();
    let ctx = context(&fake);

    run(&ctx);
    Module.upgrade(&ctx).unwrap();

    for command in fake.commands() {
        assert!(!command.contains("console.neon.tech"), "the module called the Neon API: {command}");
    }
}

#[test]
fn the_key_reaches_the_dev_shell() {
    let (fake, _serial) = machine();

    run(&context(&fake));

    assert_eq!(text(&fake, shell::USER_ENV_PATH), format!("export {KEY_KEY}='{KEY}'\n"));

    let (mode, owner) = {
        let state = fake.lock();
        (state.modes.get(shell::USER_ENV_PATH).copied(), state.owners.get(shell::USER_ENV_PATH).cloned())
    };
    assert!(mode == Some(0o600) && owner.as_deref() == Some("dev:dev"), "dev env: mode {mode:?}, owner {owner:?}");

    let zshenv = text(&fake, shell::ENV_PATH);
    assert!(zshenv.contains("source \"$HOME/.config/pupitre/env\""), ".zshenv never reads it: {zshenv:?}");
}

#[test]
fn key_never_leaves() {
    let (fake, _serial) = machine();
    let ctx = context(&fake);

    run(&ctx);

    for line in ctx.output() {
        assert!(!line.contains(KEY), "secret in output: {line}");
    }
}

#[test]
fn replay_on_an_equipped_machine_changes_nothing() {
    let (fake, _serial) = machine();
    run(&context(&fake));

    let ctx = context(&fake);
    run(&ctx);

    for (step, status) in statuses(&ctx) {
        assert_eq!(status, StepStatus::Skip, "replay: {step}");
    }
}

#[test]
fn uninstall_forgets_every_neon_key() {
    let (fake, _serial) = machine();
    run(&context(&fake));

    fake.lock()
        .write_file(env::PATH, format!("{KEY_KEY}={KEY}\nNEON_WEB_DATABASE_URL=postgresql://x\nGITHUB_TOKEN=gh\n").as_bytes(), 0o600)
        .unwrap();

    Module.uninstall(&context(&fake)).unwrap();

    for line in text(&fake, env::PATH).split('\n') {
        assert!(!line.starts_with(KEY_PREFIX), "a Neon key survived: {line}");
    }

    assert_eq!(fake.env_value("GITHUB_TOKEN"), "gh", "the other keys of the machine are not ours to remove");
    assert!(!present(&fake, BINARY_PATH), "the binary must go with the module");
    assert!(!fake.lock().links.contains_key(LINK_PATH), "the neonctl name must go with the binary");
    assert!(!present(&fake, shell::USER_ENV_PATH), "the dev shell keeps the key: {:?}", text(&fake, shell::USER_ENV_PATH));
}

#[test]
fn the_secret_is_required_by_the_contract() {
    let held = |_: &str, _: &str| Vec::new();

    let field = manifest().fields.into_iter().find(|field| field.key == "api_key").expect("the manifest declares no api_key field");

    let problem = contract::validate_field(ID, &field, &Value::Null, &held).expect("a missing key is refused");
    assert_eq!(problem.code, PROBLEM_REQUIRED, "problem = {problem:?}");
    assert!(!problem.message.is_empty(), "a refusal says what is wrong");
}

#[test]
fn login_never_asks_neonctl_without_a_key() {
    let (fake, _serial) = machine();

    let got = Module.login(&context(&fake)).unwrap();
    assert!(got.state == LoginState::SignedOut && !got.fix.is_empty(), "login = {got:?}");

    for line in fake.commands() {
        assert!(!line.contains(" me"), "neonctl me ran without a key: {line}");
    }
}

#[test]
fn login_asks_neonctl_with_the_key_the_machine_holds() {
    let cases = [
        (
            "signed in",
            r#"{"login":"jordan","email":"jordan@example.org","plan":"free"}"#,
            false,
            Login { state: LoginState::SignedIn, account: "jordan@example.org".into(), ..Login::default() },
        ),
        (
            "refused",
            "INFO: Authentication failed, deleting credentials...\n",
            true,
            Login {
                state: LoginState::Unknown,
                fix: "The Neon account did not answer the key the machine holds: reconnect it in the app and apply this service's configuration."
                    .into(),
                ..Login::default()
            },
        ),
    ];

    for (name, answer, refused, want) in cases {
        let (fake, _serial) = machine();

        {
            let mut state = fake.lock();
            state.files.insert(env::PATH.into(), format!("{KEY_KEY}={KEY}\n").into_bytes());

            if refused {
                state.refuse("neon me", answer);
            } else {
                state.answer("neon me", answer);
            }
        }

        assert_eq!(Module.login(&context(&fake)), Some(want), "{name}");

        let last = last_call(&fake);
        assert!(
            last.user == shell::USER && last.line() == format!("{BINARY_PATH} me -o json"),
            "{name}: the check runs as dev on the CLI's own command: {last:?}"
        );

        assert!(
            last.env.contains(&format!("{KEY_KEY}={KEY}")) && !last.line().contains(KEY),
            "{name}: the key travels in the environment alone: {last:?}"
        );
    }
}

#[test]
fn a_binary_whose_digest_differs_is_refused() {
    let (fake, _serial) = machine();
    fake.lock().answer(
        "api.github.com/repos/neondatabase/neonctl/releases/tags/v2.27.0",
        &format!(r#"{{"assets":[{{"name":"neonctl-linux-{}","digest":"sha256:{}"}}]}}"#, node_arch(), "0".repeat(64)),
    );

    assert!(Module.install(&context(&fake)).is_err(), "a digest that differs must fail the install");
    assert!(!present(&fake, BINARY_PATH), "the refused binary reached its destination");
}

fn downloads(fake: &FakeSys) -> usize {
    fake.commands().join("\n").matches(&format!("-o {DIR}/neonctl-linux-")).count()
}

#[test]
fn upgrade_fetches_only_a_newer_release() {
    let (fake, _serial) = machine();
    run(&context(&fake));
    let before = downloads(&fake);

    Module.upgrade(&context(&fake)).unwrap();
    assert_eq!(downloads(&fake), before, "the release on the machine must not be fetched again");

    published(&fake, "2.28.0");

    Module.upgrade(&context(&fake)).unwrap();
    assert_eq!(downloads(&fake), before + 1, "a newer release must be fetched once");
}
