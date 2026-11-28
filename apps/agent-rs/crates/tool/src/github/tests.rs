use contract::{Login, LoginState, PROBLEM_REQUIRED, StepStatus};
use gocompat::json::Value;
use modtest::{FakeSys, Options, new_context, secrets};
use modules::{Account, Context, Module as _};
use runtime::shell;
use sys::env;

use super::manifest::manifest;
use super::module::{ENV_KEY, HELPER_KEY, HOSTS_PATH, KEY_PATH, KEYRING_PATH, PKG, SOURCE_PATH, source_line};
use super::{ID, Module};
use crate::testing::{Machine as _, calls, every_step_skipped, last_call, untouched};

const TOKEN: &str = "s3cret-de-test";

fn context(fake: &FakeSys, token: &str) -> Context {
    let given = if token.is_empty() { secrets(&[]) } else { secrets(&[("token", token)]) };

    new_context(fake, Options { manifest: manifest(), secrets: given, ..Options::default() })
}

fn configured_machine() -> FakeSys {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.packages.insert(PKG.into(), "2.62.0".into());
        state.files.insert(KEYRING_PATH.into(), b"keyring".to_vec());
        state.files.insert(SOURCE_PATH.into(), source_line().into_bytes());
        state.files.insert(KEY_PATH.into(), b"PRIVATE KEY".to_vec());
        state.files.insert(format!("{KEY_PATH}.pub"), b"ssh-ed25519 AAAA staging".to_vec());
        state.files.insert(env::PATH.into(), format!("{ENV_KEY}={TOKEN}\n").into_bytes());
        state.answer("hostname", "staging");
        state.answer("gh api user", "flyleaf");
        state.answer("credential.https://github.com.helper", "!gh auth git-credential");
        state.answer("gh ssh-key list", "staging\tssh-ed25519 AAAA\t2026-09-04");
    }

    fake
}

#[test]
fn install_and_configure_are_idempotent() {
    let fake = configured_machine();
    let ctx = context(&fake, TOKEN);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    every_step_skipped(&ctx);
    untouched(&fake);
}

#[test]
fn a_rotated_token_signs_gh_in_again() {
    let fake = configured_machine();
    let ctx = context(&fake, "n3w-token");

    Module.configure(&ctx).unwrap();

    let signed_in =
        calls(&fake).iter().rfind(|call| call.line() == "gh auth login --with-token").is_some_and(|call| call.stdin == b"n3w-token\n");

    assert!(signed_in && fake.env_value(ENV_KEY) == "n3w-token", "gh must sign in again with the new token: {:?}", fake.commands());
}

#[test]
fn configure_authenticates_and_registers_the_server_key() {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.packages.insert(PKG.into(), "2.62.0".into());
        state.files.insert(KEY_PATH.into(), b"PRIVATE KEY".to_vec());
        state.files.insert(format!("{KEY_PATH}.pub"), b"ssh-ed25519 AAAA staging".to_vec());
        state.answer("hostname", "staging");
    }

    let ctx = context(&fake, TOKEN);

    Module.configure(&ctx).unwrap();

    let commands = fake.commands().join("\n");

    for wanted in ["gh auth login --with-token", "gh auth setup-git", "gh ssh-key add"] {
        assert!(commands.contains(wanted), "{wanted:?} must run on a machine that has none of it:\n{commands}");
    }

    assert_eq!(fake.env_value(ENV_KEY), TOKEN, "the token belongs in {}", env::PATH);
}

#[test]
fn secret_never_leaks() {
    let fake = configured_machine();
    let ctx = context(&fake, TOKEN);

    Module.configure(&ctx).unwrap();

    for line in ctx.output() {
        assert!(!line.contains(TOKEN), "secret in output: {line}");
    }

    for call in calls(&fake) {
        assert!(!call.line().contains(TOKEN), "the token travels on the standard input, never in argv: {:?}", call.argv);
    }
}

#[test]
fn the_secret_is_required_by_the_contract() {
    let held = |_: &str, _: &str| Vec::new();

    let field = manifest().fields.into_iter().find(|field| field.key == "token").expect("the manifest declares no token field");

    let problem = contract::validate_field(ID, &field, &Value::Null, &held).expect("a missing token is refused");
    assert_eq!(problem.code, PROBLEM_REQUIRED, "problem = {problem:?}");
    assert!(!problem.message.is_empty(), "a refusal says what is wrong");
}

#[test]
fn failed_step_reports_replay() {
    let fake = FakeSys::new();
    fake.lock().fail_package(PKG, "E: Unable to locate package gh");
    let ctx = context(&fake, TOKEN);

    assert!(Module.install(&ctx).is_err(), "expected install to fail");

    let last = ctx.events().last().cloned().unwrap();
    assert!(last.status == StepStatus::Fail && last.replay == format!("sudo pupitred install --only={ID}"), "unexpected event: {last:?}");
}

#[test]
fn status_cites_the_key_never_the_value() {
    let fake = configured_machine();
    let ctx = context(&fake, TOKEN);

    let status = Module.status(&ctx).unwrap();
    assert!(status.installed && status.configured, "unexpected status: {status:?}");

    for (label, value) in &status.credentials {
        assert_eq!(value, ENV_KEY, "{label} must cite a key of {}", env::PATH);
    }
}

#[test]
fn uninstall_leaves_the_server_key_alone() {
    let fake = configured_machine();
    fake.lock().files.insert(HOSTS_PATH.into(), format!("github.com:\n    oauth_token: {TOKEN}\n    user: flyleaf\n").into_bytes());
    let ctx = context(&fake, TOKEN);

    Module.uninstall(&ctx).unwrap();

    assert!(!fake.lock().packages.contains_key(PKG), "gh must be removed");
    assert_eq!(fake.env_value(ENV_KEY), "", "the token must leave /etc/pupitre/env");
    assert!(fake.lock().files.contains_key(KEY_PATH), "{KEY_PATH} belongs to the machine, not to this module");

    let commands = fake.commands().join("\n");
    assert!(
        commands.contains("(dev) gh auth logout --hostname github.com")
            && commands.contains(&format!("(dev) git config --global --unset-all {HELPER_KEY}")),
        "gh must be signed out and git's helper unset before gh goes:\n{commands}"
    );

    let (remove_at, logout_at) = (commands.find("apt-get"), commands.find("gh auth logout"));
    assert!(logout_at.is_some() && remove_at.is_none_or(|remove_at| logout_at < Some(remove_at)), "gh signs out while it is still there");
}

#[test]
fn uninstall_removes_the_hosts_file_when_gh_cannot_sign_out() {
    let fake = configured_machine();

    {
        let mut state = fake.lock();
        state.files.insert(HOSTS_PATH.into(), format!("github.com:\n    oauth_token: {TOKEN}\n").into_bytes());
        state.fail_program("gh", "failed to log out");
    }

    let ctx = context(&fake, TOKEN);

    Module.uninstall(&ctx).unwrap();

    assert!(!fake.lock().files.contains_key(HOSTS_PATH), "the token stayed in hosts.yml");

    let output = ctx.output().join("\n");
    assert!(output.contains("! gh could not sign out") && !output.contains(TOKEN), "the client must be told, without the token:\n{output}");
}

#[test]
fn login_reads_what_gh_auth_status_says() {
    let fix = "Reconnect the GitHub account in the app and apply this service's configuration; or run gh auth login in a terminal on this server.";
    let unanswered =
        "gh did not answer its own check: read this service again in a moment, or run gh auth status in a terminal on this server.";

    let cases = [
        (
            "signed in",
            r#"{"hosts":{"github.com":[{"state":"success","active":true,"host":"github.com","login":"flyleaf","tokenSource":"GITHUB_TOKEN"}]}}"#,
            false,
            Login { state: LoginState::SignedIn, account: "flyleaf".into(), ..Login::default() },
        ),
        ("nobody", r#"{"hosts":{}}"#, true, Login { state: LoginState::SignedOut, fix: fix.into(), ..Login::default() }),
        (
            "revoked",
            r#"{"hosts":{"github.com":[{"state":"error","error":"non-200 OK status code: 401 Unauthorized","active":true,"host":"github.com","login":""}]}}"#,
            true,
            Login { state: LoginState::SignedOut, fix: fix.into(), ..Login::default() },
        ),
        (
            "unreachable",
            r#"{"hosts":{"github.com":[{"state":"error","error":"dial tcp: lookup api.github.com: no such host","active":true,"host":"github.com","login":""}]}}"#,
            true,
            Login { state: LoginState::Unknown, fix: unanswered.into(), ..Login::default() },
        ),
    ];

    for (name, answer, refused, want) in cases {
        let fake = configured_machine();

        if refused {
            fake.lock().refuse("gh auth status", answer);
        } else {
            fake.lock().answer("gh auth status", answer);
        }

        let got = Module.login(&context(&fake, ""));
        assert_eq!(got, Some(want), "{name}");

        let last = last_call(&fake);
        assert!(
            last.user == shell::USER && last.line() == "gh auth status --active --json hosts",
            "{name}: the check runs as dev on gh's own command: {last:?}"
        );
    }
}
