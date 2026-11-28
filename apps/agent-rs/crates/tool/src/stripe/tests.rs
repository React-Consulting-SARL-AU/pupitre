use contract::{Login, LoginState};
use modtest::{DOWNLOADED, FakeSys, Options, digest, new_context, secrets};
use modules::download::{self, DIR};
use modules::{Account, Context, Module as _, StepError};
use runtime::shell;

use super::manifest::manifest;
use super::module::RELEASE;
use super::{BIN_PATH, ID, Module, PROGRAM};
use crate::testing::{Machine as _, every_step_skipped, last_call, present, text, untouched};

const HELD: &str = "rk_test_s3cret-de-test";
const VERSION: &str = "1.50.11";
const NEWER: &str = "1.51.0";

const LATEST_URL: &str = "https://github.com/stripe/stripe-cli/releases/latest/download/stripe-linux-checksums.txt";

fn checksums(version: &str) -> String {
    format!("{}  {}\n", digest(DOWNLOADED), (RELEASE.asset)(version))
}

fn publish(fake: &FakeSys, version: &str) {
    fake.lock().answer(
        &format!("-w %{{redirect_url}} {LATEST_URL}"),
        &format!("https://github.com/stripe/stripe-cli/releases/download/v{version}/stripe-linux-checksums.txt"),
    );
}

fn machine(published: &str) -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().users.insert("dev".into(), "/home/dev".into());
    publish(&fake, published);

    for version in [VERSION, NEWER] {
        let mut state = fake.lock();
        state.answer(&format!("releases/download/v{version}/stripe-linux-checksums.txt"), &checksums(version));
        state.archives.insert(format!("{DIR}/{}", (RELEASE.asset)(version)), vec![PROGRAM.into()]);
    }

    fake
}

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), secrets: secrets(&[("api_key", HELD)]), ..Options::default() })
}

fn run(fake: &FakeSys) -> Context {
    let ctx = context(fake);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    ctx
}

#[test]
fn the_binary_lands_checked_and_the_token_reaches_the_dev_shell() {
    let fake = machine(VERSION);

    let ctx = run(&fake);

    let owner = fake.lock().owners.get(BIN_PATH).cloned().unwrap_or_default();
    assert!(!text(&fake, BIN_PATH).is_empty() && owner.is_empty(), "the binary must be root's under /usr/local/bin: {owner:?}");

    assert_eq!(fake.env_value("STRIPE_API_KEY"), HELD, "the secret must be stored under root");

    let exported = text(&fake, shell::USER_ENV_PATH);
    assert!(exported.contains(&format!("export STRIPE_API_KEY='{HELD}'")), "the dev shell must export the secret:\n{exported}");

    for line in ctx.output() {
        assert!(!line.contains(HELD), "the secret leaked into the journal: {line}");
    }

    let status = Module.status(&context(&fake)).unwrap();
    assert!(status.installed && status.configured && status.version == VERSION, "status = {status:?}");
}

#[test]
fn replay_mutates_nothing() {
    let fake = machine(VERSION);
    run(&fake);

    fake.lock().mutations.clear();
    let ctx = run(&fake);

    untouched(&fake);
    every_step_skipped(&ctx);
}

#[test]
fn a_wrong_checksum_is_refused() {
    let fake = machine(VERSION);
    fake.lock().answer(
        &format!("releases/download/v{VERSION}/stripe-linux-checksums.txt"),
        &format!("{}  {}\n", "0".repeat(64), (RELEASE.asset)(VERSION)),
    );

    assert!(Module.install(&context(&fake)).is_err(), "an archive whose digest is not the published one must be refused");
    assert!(!present(&fake, BIN_PATH), "nothing must be installed");
}

#[test]
fn upgrade_follows_the_release() {
    let fake = machine(VERSION);
    run(&fake);

    publish(&fake, NEWER);

    Module.upgrade(&context(&fake)).unwrap();

    assert_eq!(download::recorded(&context(&fake), ID), NEWER);
}

#[test]
fn uninstall_forgets_the_binary_and_the_secret() {
    let fake = machine(VERSION);
    run(&fake);

    Module.uninstall(&context(&fake)).unwrap();

    assert!(
        !present(&fake, BIN_PATH)
            && fake.env_value("STRIPE_API_KEY").is_empty()
            && !text(&fake, shell::USER_ENV_PATH).contains("STRIPE_API_KEY"),
        "the binary and the secret must go"
    );
}

#[test]
fn failed_install_carries_its_replay_command() {
    let fake = machine(VERSION);
    fake.lock().fail_program("tar", "tar: Unexpected EOF in archive");

    let error = Module.install(&context(&fake)).expect_err("expected the install to fail");

    let step = error.downcast_ref::<StepError>();
    assert!(step.is_some_and(|step| step.replay == format!("sudo pupitred install --only={ID}")), "unexpected error: {error:?}");
}

#[test]
fn login_asks_the_cli_with_the_secret_in_its_environment() {
    let fake = machine(VERSION);

    let got = Module.login(&context(&fake)).unwrap();
    assert_eq!(got.state, LoginState::SignedOut, "without a secret the login is signed out: {got:?}");

    run(&fake);
    fake.lock().answer("stripe get /v1/account", r#"{"id":"acct_1","settings":{"dashboard":{"display_name":"Pupitre Studio"}}}"#);

    let got = Module.login(&context(&fake));
    assert_eq!(got, Some(Login { state: LoginState::SignedIn, account: "Pupitre Studio".into(), ..Login::default() }));

    let last = last_call(&fake);
    assert!(
        last.env.contains(&format!("STRIPE_API_KEY={HELD}")) && !last.line().contains(HELD),
        "the secret travels in the environment, never in argv: {last:?}"
    );

    {
        let mut state = fake.lock();
        state.answers.remove("stripe get /v1/account");
        state.refuse("stripe get /v1/account", "Unauthorized\n");
    }

    let got = Module.login(&context(&fake)).unwrap();
    assert_eq!(got.state, LoginState::Unknown, "a refused secret is unknown with a fix: {got:?}");
}
