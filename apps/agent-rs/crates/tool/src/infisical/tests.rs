use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use contract::{Login, LoginState, StepStatus};
use modtest::{DOWNLOADED, FakeSys, Options, digest, new_context, secrets, values};
use modules::download::{self, DIR};
use modules::{Account, Context, Module as _};
use runtime::shell;
use serde_json::json;

use super::manifest::manifest;
use super::module::{CLIENT_ID_KEY, CLIENT_SECRET_KEY, DOMAIN_KEY, RELEASE};
use super::{BIN_PATH, ID, Module, PROGRAM, export, project_id, ready};
use crate::testing::{Call, Machine as _, calls, every_step_skipped, present, text, untouched};

const CLIENT_ID: &str = "5c2f1b0e-7a3d-4c1e-9f2a-0b8d6e4c2a1f";
const CLIENT_SECRET: &str = "s3cret-de-test";
const DOMAIN: &str = "https://eu.infisical.com";
const VERSION: &str = "0.45.4";
const NEWER: &str = "0.46.0";

const LATEST_URL: &str = "https://github.com/Infisical/cli/releases/latest/download/checksums.txt";

fn access_token_of() -> String {
    format!("eyJhbGciOiJIUzI1NiJ9.{}.c2lnbmF0dXJl", URL_SAFE_NO_PAD.encode(r#"{"identityId":"id-1","identityName":"pupitre-vps"}"#))
}

fn checksums(version: &str) -> String {
    format!("{}  {}\n", digest(DOWNLOADED), (RELEASE.asset)(version))
}

fn publish(fake: &FakeSys, version: &str) {
    fake.lock().answer(
        &format!("-w %{{redirect_url}} {LATEST_URL}"),
        &format!("https://github.com/Infisical/cli/releases/download/v{version}/checksums.txt"),
    );
}

fn machine(published: &str) -> FakeSys {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.users.insert("dev".into(), "/home/dev".into());
        state.answer("infisical login", &access_token_of());
    }

    publish(&fake, published);

    for version in [VERSION, NEWER] {
        let mut state = fake.lock();
        state.answer(&format!("releases/download/v{version}/checksums.txt"), &checksums(version));
        state.archives.insert(format!("{DIR}/{}", (RELEASE.asset)(version)), vec![PROGRAM.into()]);
    }

    fake
}

fn context(fake: &FakeSys) -> Context {
    new_context(
        fake,
        Options {
            manifest: manifest(),
            values: values(json!({"domain": DOMAIN, "client_id": CLIENT_ID})),
            secrets: secrets(&[("client_secret", CLIENT_SECRET)]),
            ..Options::default()
        },
    )
}

fn run(fake: &FakeSys) -> Context {
    let ctx = context(fake);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    ctx
}

fn last_call_to(fake: &FakeSys, fragment: &str) -> Call {
    let mut recorded = calls(fake);
    let found = recorded.iter().rposition(|call| call.line().contains(fragment));

    match found {
        Some(at) => recorded.swap_remove(at),
        None => panic!("no call to {fragment:?} among {:?}", fake.commands()),
    }
}

fn logins(fake: &FakeSys) -> usize {
    calls(fake).iter().filter(|call| call.line().contains("infisical login")).count()
}

fn refuse_logins(fake: &FakeSys) {
    let mut state = fake.lock();
    state.answers.remove("infisical login");
    state.refuse("infisical login", "");
}

#[test]
fn the_binary_lands_checked_and_the_identity_reaches_the_dev_shell() {
    let fake = machine(VERSION);

    let ctx = run(&fake);

    let owner = fake.lock().owners.get(BIN_PATH).cloned().unwrap_or_default();
    assert!(!text(&fake, BIN_PATH).is_empty() && owner.is_empty(), "the binary must be root's under /usr/local/bin: {owner:?}");

    let exported = text(&fake, shell::USER_ENV_PATH);

    for (key, value) in [(CLIENT_ID_KEY, CLIENT_ID), (CLIENT_SECRET_KEY, CLIENT_SECRET), (DOMAIN_KEY, DOMAIN)] {
        assert_eq!(fake.env_value(key), value, "{key} must be stored under root");
        assert!(exported.contains(&format!("export {key}='{value}'")), "the dev shell must export {key}:\n{exported}");
    }

    for line in ctx.output() {
        assert!(!line.contains(CLIENT_SECRET) && !line.contains(&access_token_of()), "a secret leaked into the journal: {line}");
    }

    let status = Module.status(&context(&fake)).unwrap();
    assert!(
        status.installed
            && status.configured
            && status.version == VERSION
            && status.credentials.get("Machine identity client secret").map(String::as_str) == Some(CLIENT_SECRET_KEY),
        "status = {status:?}"
    );
}

#[test]
fn a_new_identity_is_checked_once_against_its_instance() {
    let fake = machine(VERSION);
    run(&fake);

    let login = last_call_to(&fake, "infisical login");

    assert!(
        login.user == shell::USER && !login.argv.iter().any(|arg| arg.contains(CLIENT_SECRET)),
        "the login runs as dev with the secret out of argv: {login:?}"
    );

    for wanted in [format!("{CLIENT_SECRET_KEY}={CLIENT_SECRET}"), format!("{DOMAIN_KEY}={DOMAIN}"), "INFISICAL_DISABLE_TELEMETRY=1".into()]
    {
        assert!(login.env.contains(&wanted), "the login environment lacks {}", wanted.split('=').next().unwrap_or_default());
    }

    let before = logins(&fake);
    run(&fake);

    assert_eq!(logins(&fake), before, "an unchanged identity is not checked again");
}

#[test]
fn a_refused_identity_warns_without_failing() {
    let fake = machine(VERSION);
    refuse_logins(&fake);

    let ctx = run(&fake);

    let warned =
        ctx.events().iter().any(|event| event.step == "verify-identity" && event.status == StepStatus::Ok && !event.message.is_empty());

    assert!(warned, "a refused identity must warn on verify-identity: {:?}", ctx.events());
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
    fake.lock()
        .answer(&format!("releases/download/v{VERSION}/checksums.txt"), &format!("{}  {}\n", "0".repeat(64), (RELEASE.asset)(VERSION)));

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
fn uninstall_forgets_the_binary_and_the_identity() {
    let fake = machine(VERSION);
    run(&fake);

    Module.uninstall(&context(&fake)).unwrap();

    assert!(!present(&fake, BIN_PATH), "the binary must go");

    for key in [CLIENT_ID_KEY, CLIENT_SECRET_KEY, DOMAIN_KEY] {
        assert!(fake.env_value(key).is_empty() && !text(&fake, shell::USER_ENV_PATH).contains(key), "{key} must go");
    }
}

#[test]
fn login_names_the_identity_the_access_token_carries() {
    let fake = machine(VERSION);

    let got = Module.login(&context(&fake)).unwrap();
    assert_eq!(got.state, LoginState::SignedOut, "without an identity the login is signed out: {got:?}");

    run(&fake);

    let got = Module.login(&context(&fake));
    assert_eq!(got, Some(Login { state: LoginState::SignedIn, account: "pupitre-vps".into(), ..Login::default() }));

    fake.lock().answer("infisical login", "not-a-jwt");

    let got = Module.login(&context(&fake)).unwrap();
    assert_eq!(got.account, CLIENT_ID, "an unnamed identity stands by its client ID: {got:?}");

    refuse_logins(&fake);

    let got = Module.login(&context(&fake)).unwrap();
    assert!(got.state == LoginState::Unknown && !got.fix.is_empty(), "a refused identity is unknown with a fix: {got:?}");
}

#[test]
fn project_id_reads_both_files_the_cli_writes() {
    let cases = [
        (".infisical.json", r#"{"workspaceId":"63ee5410a45f7a1ed39ba118","defaultEnvironment":"dev"}"#, "63ee5410a45f7a1ed39ba118"),
        (".infisical.json", r#"{"workspaceId":"a b; rm -rf /"}"#, ""),
        (".infisical.json", "not json", ""),
        (
            ".infisical.yaml",
            "version: 1\nsecrets-management:\n  project-id: \"b1f3c0de-1234-4abc-9def-0123456789ab\"\n  environment: dev\n",
            "b1f3c0de-1234-4abc-9def-0123456789ab",
        ),
        (".infisical.yaml", "version: 1\nsecrets-management:\n  project-id: 63ee5410 # from infisical init\n", "63ee5410"),
        (".infisical.yaml", "version: 1\ngeneral:\n  domain: https://eu.infisical.com\n", ""),
    ];

    for (name, raw, want) in cases {
        assert_eq!(project_id(name, raw.as_bytes()), want, "project_id({name}, {raw:?})");
    }
}

#[test]
fn export_hands_the_project_and_the_access_token_through_the_environment() {
    let fake = machine(VERSION);
    run(&fake);
    fake.lock().answer("secrets export", "DATABASE_URL='postgres://dev@127.0.0.1/flyleaf'\n");

    let dir = "/home/dev/projects/flyleaf";
    let ctx = context(&fake);

    assert!(ready(&ctx), "a configured machine is ready to export");

    let content = export(&ctx, dir, "63ee5410").unwrap();
    assert_eq!(String::from_utf8_lossy(&content), "DATABASE_URL='postgres://dev@127.0.0.1/flyleaf'\n");

    let call = last_call_to(&fake, "secrets export");

    assert!(
        call.user == shell::USER && call.dir == dir,
        "the export runs as dev in the project's folder, where the CLI reads its environment: {call:?}"
    );

    for wanted in
        [format!("INFISICAL_TOKEN={}", access_token_of()), "INFISICAL_PROJECT_ID=63ee5410".into(), format!("{DOMAIN_KEY}={DOMAIN}")]
    {
        assert!(call.env.contains(&wanted), "the export environment lacks {}", wanted.split('=').next().unwrap_or_default());
    }

    assert!(!call.line().contains(&access_token_of()), "the access token never travels in argv");

    for line in ctx.output() {
        assert!(!line.contains("postgres://") && !line.contains(&access_token_of()), "a secret leaked into the journal: {line}");
    }
}

#[test]
fn not_ready_without_the_binary_or_the_identity() {
    let fake = machine(VERSION);

    assert!(!ready(&context(&fake)), "an empty machine is not ready");

    Module.install(&context(&fake)).unwrap();

    assert!(!ready(&context(&fake)), "a binary without an identity is not ready");
}
