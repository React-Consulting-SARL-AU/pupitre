use contract::{Login, LoginState, ServiceState};
use modtest::{FakeSys, Options, new_context, secrets, values};
use modules::{Account, Context, Module as _, StepError};
use runtime::{mise, shell};
use serde_json::json;
use sys::env;

use super::manifest::manifest;
use super::module::{ACCOUNT_KEY, TOKEN_KEY, TOOL};
use super::{ID, Module};
use crate::testing::{Machine as _, calls, every_step_skipped, last_call, present, text, untouched};

const API_TOKEN: &str = "cf_s3cret-de-test";
const ACCOUNT: &str = "407880e9a2f71d528020f4201d604548";

fn context(fake: &FakeSys) -> Context {
    new_context(
        fake,
        Options {
            manifest: manifest(),
            values: values(json!({"account_id": ACCOUNT})),
            secrets: secrets(&[("api_token", API_TOKEN)]),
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

fn configured_machine() -> FakeSys {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.files.insert(mise::PATH.into(), b"mise".to_vec());
        state.tools.insert(TOOL.into(), "4.131.1".into());
        state.files.insert(env::PATH.into(), format!("{TOKEN_KEY}={API_TOKEN}\n{ACCOUNT_KEY}={ACCOUNT}\n").into_bytes());
        state.files.insert(
            shell::USER_ENV_PATH.into(),
            format!("export {ACCOUNT_KEY}='{ACCOUNT}'\nexport {TOKEN_KEY}='{API_TOKEN}'\n").into_bytes(),
        );
        state.files.insert(
            shell::ENV_PATH.into(),
            b"# >>> pupitre pupitre-env >>>\n[[ -r \"$HOME/.config/pupitre/env\" ]] && source \"$HOME/.config/pupitre/env\"\n# <<< pupitre pupitre-env <<<\n"
                .to_vec(),
        );
    }

    fake
}

fn tool_version(fake: &FakeSys) -> String {
    fake.lock().tools.get(TOOL).cloned().unwrap_or_default()
}

#[test]
fn the_cli_lands_and_the_token_reaches_the_dev_shell() {
    let fake = FakeSys::new();
    run(&fake);

    assert!(!tool_version(&fake).is_empty(), "the CLI must be installed by mise: {:?}", fake.lock().tools);

    assert!(
        fake.env_value(TOKEN_KEY) == API_TOKEN && fake.env_value(ACCOUNT_KEY) == ACCOUNT,
        "root's file holds {:?} / {:?}",
        fake.env_value(TOKEN_KEY),
        fake.env_value(ACCOUNT_KEY)
    );

    let exported = text(&fake, shell::USER_ENV_PATH);
    assert!(
        exported.contains(&format!("export {TOKEN_KEY}='{API_TOKEN}'")) && exported.contains(&format!("export {ACCOUNT_KEY}='{ACCOUNT}'")),
        "dev env = {exported:?}"
    );

    let (mode, owner) = {
        let state = fake.lock();
        (state.modes.get(shell::USER_ENV_PATH).copied(), state.owners.get(shell::USER_ENV_PATH).cloned())
    };
    assert!(mode == Some(0o600) && owner.as_deref() == Some("dev:dev"), "dev env: mode {mode:?}, owner {owner:?}");

    let status = Module.status(&context(&fake)).unwrap();
    assert!(
        status.installed
            && status.configured
            && status.state == ServiceState::Running
            && status.credentials.get("API token").map(String::as_str) == Some(TOKEN_KEY),
        "status = {status:?}"
    );
}

#[test]
fn replay_mutates_nothing() {
    let fake = configured_machine();

    let ctx = run(&fake);

    every_step_skipped(&ctx);
    untouched(&fake);
}

#[test]
fn secret_never_leaks() {
    let fake = FakeSys::new();
    let ctx = run(&fake);

    for line in ctx.output() {
        assert!(!line.contains(API_TOKEN), "secret in output: {line}");
    }

    for call in calls(&fake) {
        assert!(!call.line().contains(API_TOKEN), "the token never travels in argv: {:?}", call.argv);
    }
}

#[test]
fn uninstall_forgets_the_cli_and_both_variables() {
    let fake = configured_machine();

    Module.uninstall(&context(&fake)).unwrap();

    assert!(
        tool_version(&fake).is_empty() && fake.env_value(TOKEN_KEY).is_empty() && fake.env_value(ACCOUNT_KEY).is_empty(),
        "something survives: tools {:?}, env {:?}",
        fake.lock().tools,
        text(&fake, env::PATH)
    );

    assert!(!present(&fake, shell::USER_ENV_PATH), "the dev shell keeps a variable: {:?}", text(&fake, shell::USER_ENV_PATH));

    let status = Module.status(&context(&fake)).unwrap();
    assert!(!status.installed, "status = {status:?}");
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
fn login_asks_wrangler_whoami_with_the_token_the_machine_holds() {
    let bare = FakeSys::new();

    let got = Module.login(&context(&bare)).unwrap();
    assert!(got.state == LoginState::SignedOut && !got.fix.is_empty(), "without a token the login is signed out with a fix: {got:?}");

    for line in bare.commands() {
        assert!(!line.contains("whoami"), "wrangler whoami ran without a token: {line}");
    }

    let cases = [
        (
            "a user token",
            format!(r#"{{"loggedIn":true,"authType":"API Token","email":"jordan@example.org","accounts":[{{"id":"{ACCOUNT}","name":"Flyleaf"}}]}}"#),
            false,
            Login { state: LoginState::SignedIn, account: "jordan@example.org".into(), ..Login::default() },
        ),
        (
            "an account token",
            format!(
                r#"{{"loggedIn":true,"authType":"API Token","accounts":[{{"id":"other","name":"Other"}},{{"id":"{ACCOUNT}","name":"Flyleaf"}}]}}"#
            ),
            false,
            Login { state: LoginState::SignedIn, account: "Flyleaf".into(), ..Login::default() },
        ),
        (
            "refused",
            String::new(),
            true,
            Login {
                state: LoginState::Unknown,
                fix: "The Cloudflare account did not answer the key the machine holds: reconnect it in the app and apply this service's configuration.".into(),
                ..Login::default()
            },
        ),
    ];

    for (name, answer, refused, want) in cases {
        let fake = configured_machine();

        if refused {
            fake.lock().refuse("wrangler whoami", &answer);
        } else {
            fake.lock().answer("wrangler whoami", &answer);
        }

        assert_eq!(Module.login(&context(&fake)), Some(want), "{name}");

        let last = last_call(&fake);
        assert!(
            last.user == shell::USER && last.line() == "wrangler whoami --json",
            "{name}: the check runs as dev on the CLI's own command: {last:?}"
        );

        assert!(
            last.env.contains(&format!("{TOKEN_KEY}={API_TOKEN}")) && last.env.contains(&format!("{ACCOUNT_KEY}={ACCOUNT}")),
            "{name}: the variables travel in the environment: {:?}",
            last.env
        );
    }
}
