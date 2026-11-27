use contract::{Login, LoginState};
use modtest::{FakeSys, Options, new_context, secrets};
use modules::{Account, Context, Module as _, StepError};
use runtime::{mise, shell};

use super::manifest::manifest;
use super::module::{TOKEN_KEY, TOOL};
use super::{ID, Module};
use crate::testing::{Machine as _, every_step_skipped, last_call, text, untouched};

const HELD: &str = "vc_s3cret-de-test";

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), secrets: secrets(&[("token", HELD)]), ..Options::default() })
}

fn run(fake: &FakeSys) -> Context {
    let ctx = context(fake);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    ctx
}

fn tool_version(fake: &FakeSys) -> String {
    fake.lock().tools.get(TOOL).cloned().unwrap_or_default()
}

#[test]
fn the_cli_lands_and_the_token_reaches_the_dev_shell() {
    let fake = FakeSys::new();

    let ctx = run(&fake);

    assert!(!tool_version(&fake).is_empty(), "the CLI must be installed by mise: {:?}", fake.lock().tools);
    assert_eq!(fake.env_value(TOKEN_KEY), HELD, "the token must be stored under root");

    let exported = text(&fake, shell::USER_ENV_PATH);
    assert!(exported.contains(&format!("export {TOKEN_KEY}='{HELD}'")), "the dev shell must export the token:\n{exported}");

    for line in ctx.output() {
        assert!(!line.contains(HELD), "the token leaked into the journal: {line}");
    }

    let status = Module.status(&context(&fake)).unwrap();
    assert!(
        status.installed && status.configured && status.credentials.get("Vercel token").map(String::as_str) == Some(TOKEN_KEY),
        "status = {status:?}"
    );
}

#[test]
fn replay_mutates_nothing() {
    let fake = FakeSys::new();
    run(&fake);

    fake.lock().mutations.clear();
    let ctx = run(&fake);

    untouched(&fake);
    every_step_skipped(&ctx);
}

#[test]
fn uninstall_forgets_the_token() {
    let fake = FakeSys::new();
    run(&fake);

    Module.uninstall(&context(&fake)).unwrap();

    assert!(
        tool_version(&fake).is_empty() && fake.env_value(TOKEN_KEY).is_empty() && !text(&fake, shell::USER_ENV_PATH).contains(TOKEN_KEY),
        "the CLI and the token must go"
    );
}

#[test]
fn failed_install_carries_its_replay_command() {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.files.insert(mise::PATH.into(), b"mise".to_vec());
        state.fail_program("mise", "mise: npm backend unavailable");
    }

    let error = Module.install(&context(&fake)).expect_err("expected the install to fail");

    let step = error.downcast_ref::<StepError>();
    assert!(step.is_some_and(|step| step.replay == format!("sudo pupitred install --only={ID}")), "unexpected error: {error:?}");
}

#[test]
fn login_reads_what_vercel_whoami_says() {
    let fake = FakeSys::new();

    let got = Module.login(&context(&fake)).unwrap();
    assert_eq!(got.state, LoginState::SignedOut, "without a token the login is signed out: {got:?}");

    run(&fake);
    fake.lock().answer("vercel whoami", "> jordan-monier\n");

    let got = Module.login(&context(&fake));
    assert_eq!(got, Some(Login { state: LoginState::SignedIn, account: "jordan-monier".into(), ..Login::default() }));

    let last = last_call(&fake);
    assert!(
        last.env.contains(&format!("{TOKEN_KEY}={HELD}")) && !last.line().contains(HELD),
        "the token travels in the environment, never in argv: {last:?}"
    );

    {
        let mut state = fake.lock();
        state.answers.remove("vercel whoami");
        state.refuse("vercel whoami", "Error: The specified token is not valid.\n");
    }

    let got = Module.login(&context(&fake)).unwrap();
    assert_eq!(got.state, LoginState::Unknown, "a refused token is unknown with a fix: {got:?}");
}
