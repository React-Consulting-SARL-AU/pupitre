use contract::{ErrorCode, Login, LoginState, PROBLEM_REQUIRED, StepStatus};
use gocompat::json::Value;
use modtest::{FakeSys, Options, new_context, secrets};
use modules::{Account, Context, Module as _};
use registry::DEFAULT_CONF;
use runtime::shell;
use sys::env;

use super::env::{CONFIG_NAME, EXAMPLE_NAME, TARGET_NAME, TEMPLATE_NAME};
use super::manifest::manifest;
use super::module::{ENV_KEY, KEYRING_PATH, PKG, PROGRAM, SOURCE_PATH, source_line};
use super::{ID, Module, env as project_env};
use crate::infisical;
use crate::testing::{Machine as _, calls, every_step_skipped, last_call, present, text, untouched};

pub(super) const TOKEN: &str = "s3cret-de-test";
const INJECTED: &str = "DATABASE_URL=postgres://dev:motdepasse@127.0.0.1/flyleaf\nAUTH_SECRET=au-secret\n";

const PROJECTS: &str = "web|flyleaf/apps/web|-|bun|web.localhost|3000|app|bun run dev
api|flyleaf/apps/api|-|bun|api.localhost|3001|-|bun run api
";

pub(super) const HOME: &str = "/home/dev/projects/flyleaf/apps/web";
pub(super) const ROOT: &str = "/home/dev/projects/flyleaf";
pub(super) const TARGET: &str = "/home/dev/projects/flyleaf/apps/web/.env.local";
pub(super) const EXAMPLE: &str = "DATABASE_URL=\nAUTH_SECRET=\n";

pub(super) fn context(fake: &FakeSys, token: &str) -> Context {
    let given = if token.is_empty() { secrets(&[]) } else { secrets(&[("service_account_token", token)]) };

    new_context(fake, Options { manifest: manifest(), secrets: given, ..Options::default() })
}

pub(super) fn machine() -> FakeSys {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.packages.insert(PKG.into(), "2.32.0".into());
        state.files.insert(DEFAULT_CONF.into(), PROJECTS.as_bytes().to_vec());
        state.files.insert(format!("{HOME}/{TEMPLATE_NAME}"), b"DATABASE_URL={{ op://{{OP_VAULT}}/{{OP_ITEM}}/url }}\n".to_vec());
        state.files.insert(format!("{ROOT}/{CONFIG_NAME}"), br#"{"vault":"Dev","item":"flyleaf"}"#.to_vec());
        state.answer("op inject", INJECTED.trim_end_matches('\n'));
    }

    fake
}

fn configured_machine() -> FakeSys {
    let fake = machine();

    {
        let mut state = fake.lock();
        state.files.insert(KEYRING_PATH.into(), b"keyring".to_vec());
        state.files.insert(SOURCE_PATH.into(), source_line().into_bytes());
        state.files.insert(env::PATH.into(), format!("{ENV_KEY}={TOKEN}\n").into_bytes());
        state.files.insert(shell::USER_ENV_PATH.into(), format!("export {ENV_KEY}='{TOKEN}'\n").into_bytes());
        state.files.insert(
            shell::ENV_PATH.into(),
            b"# >>> pupitre pupitre-env >>>\n[[ -r \"$HOME/.config/pupitre/env\" ]] && source \"$HOME/.config/pupitre/env\"\n# <<< pupitre pupitre-env <<<\n"
                .to_vec(),
        );
    }

    fake
}

fn mode_and_owner(fake: &FakeSys, path: &str) -> (Option<u32>, Option<String>) {
    let state = fake.lock();

    (state.modes.get(path).copied(), state.owners.get(path).cloned())
}

fn refusal(error: &modules::Error) -> &protocol::Error {
    error.downcast_ref::<protocol::Error>().unwrap_or_else(|| panic!("want a protocol refusal, got {error:?}"))
}

fn without_op(fake: &FakeSys) {
    fake.lock().packages.remove(PKG);
}

#[test]
fn the_token_reaches_the_dev_shell_and_leaves_with_the_module() {
    let fake = machine();
    let ctx = context(&fake, TOKEN);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    assert_eq!(text(&fake, shell::USER_ENV_PATH), format!("export {ENV_KEY}='{TOKEN}'\n"), "dev env");

    let (mode, owner) = mode_and_owner(&fake, shell::USER_ENV_PATH);
    assert!(mode == Some(0o600) && owner.as_deref() == Some("dev:dev"), "dev env: mode {mode:?}, owner {owner:?}");

    Module.uninstall(&context(&fake, "")).unwrap();

    assert!(
        !present(&fake, shell::USER_ENV_PATH) && fake.env_value(ENV_KEY).is_empty(),
        "the token survives: {:?} / {:?}",
        text(&fake, shell::USER_ENV_PATH),
        fake.env_value(ENV_KEY)
    );
}

#[test]
fn install_and_configure_are_idempotent() {
    let fake = configured_machine();
    let ctx = context(&fake, TOKEN);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    every_step_skipped(&ctx);
    untouched(&fake);

    for line in fake.commands() {
        assert!(!line.contains("vault list"), "a token already verified must not be asked of 1Password again: {line}");
    }
}

#[test]
fn the_secret_is_required_by_the_contract() {
    let held = |_: &str, _: &str| Vec::new();

    let field = manifest()
        .fields
        .into_iter()
        .find(|field| field.key == "service_account_token")
        .expect("the manifest declares no service_account_token field");

    let problem = contract::validate_field(ID, &field, &Value::Null, &held).expect("a missing token is refused");
    assert_eq!(problem.code, PROBLEM_REQUIRED, "problem = {problem:?}");
    assert!(!problem.message.is_empty(), "a refusal says what is wrong");
}

#[test]
fn secret_never_leaks() {
    let fake = machine();
    let ctx = context(&fake, TOKEN);

    Module.configure(&ctx).unwrap();
    project_env(&ctx, "flyleaf", "web", false).unwrap_or_else(|error| panic!("{error}"));

    for line in ctx.output() {
        assert!(!line.contains(TOKEN) && !line.contains("motdepasse"), "secret in output: {line}");
    }

    for call in calls(&fake) {
        assert!(!call.line().contains(TOKEN), "the token travels in the environment, never in argv: {:?}", call.argv);
    }
}

#[test]
fn failed_step_reports_replay() {
    let fake = FakeSys::new();
    fake.lock().fail_package(PKG, "E: Unable to locate package 1password-cli");
    let ctx = context(&fake, TOKEN);

    assert!(Module.install(&ctx).is_err(), "expected install to fail");

    let last = ctx.events().last().cloned().unwrap();
    assert!(last.status == StepStatus::Fail && last.replay == format!("sudo pupitred install --only={ID}"), "unexpected event: {last:?}");
}

#[test]
fn env_injects_the_template_and_returns_keys_only() {
    let fake = machine();
    let ctx = context(&fake, TOKEN);

    let result = project_env(&ctx, "flyleaf", "web", false).unwrap();
    assert!(result.path == TARGET && result.written, "unexpected result: {result:?}");
    assert_eq!(result.keys.join(","), "DATABASE_URL,AUTH_SECRET", "the keys of the file, in its order");

    for key in &result.keys {
        assert!(!key.contains('=') && !key.contains("motdepasse"), "a key is a name, never a value: {key:?}");
    }

    assert_eq!(text(&fake, TARGET), INJECTED, "unexpected file");

    let (mode, owner) = mode_and_owner(&fake, TARGET);
    assert!(mode == Some(0o600) && owner.as_deref() == Some("dev:dev"), ".env.local must be 0600 and owned by dev: {mode:?} {owner:?}");

    let sent = calls(&fake)
        .into_iter()
        .rfind(|call| call.argv.len() > 1 && call.argv[0] == PROGRAM)
        .map(|call| String::from_utf8_lossy(&call.stdin).into_owned())
        .unwrap_or_default();

    assert!(sent.contains("op://Dev/flyleaf/url"), "the placeholders of the template must be substituted before op sees it: {sent:?}");
}

#[test]
fn env_keeps_an_existing_file_unless_forced() {
    let fake = machine();
    fake.lock().files.insert(TARGET.into(), b"DATABASE_URL=deja-la\n".to_vec());
    let ctx = context(&fake, TOKEN);

    let result = project_env(&ctx, "flyleaf", "web", false).unwrap();
    assert!(!result.written && text(&fake, TARGET) == "DATABASE_URL=deja-la\n", "nothing must be rewritten: {result:?}");

    let forced = project_env(&ctx, "flyleaf", "web", true).unwrap();
    assert!(forced.written && text(&fake, TARGET) == INJECTED, "force must regenerate: {forced:?}");
}

#[test]
fn env_falls_back_on_the_versioned_example_without_a_secret_manager() {
    let fake = machine();
    without_op(&fake);
    fake.lock().files.insert(format!("{HOME}/{EXAMPLE_NAME}"), EXAMPLE.as_bytes().to_vec());
    let ctx = context(&fake, "");

    let result = project_env(&ctx, "flyleaf", "web", false).unwrap();
    assert!(result.written && text(&fake, TARGET) == EXAMPLE, "the example is the fallback: {result:?}");
}

#[test]
fn env_answers_no_template_when_the_repository_versions_nothing() {
    let fake = machine();
    fake.lock().files.remove(&format!("{HOME}/{TEMPLATE_NAME}"));
    let ctx = context(&fake, TOKEN);

    let result = project_env(&ctx, "flyleaf", "web", false).unwrap();
    assert!(
        !result.template && !result.written && result.keys.is_empty() && result.path == TARGET,
        "want an empty answer at the target, got {result:?}"
    );

    assert!(!present(&fake, TARGET), "nothing must be written without a template");

    fake.lock().files.insert(TARGET.into(), b"PORT=3000\n".to_vec());

    let kept = project_env(&ctx, "flyleaf", "web", false).unwrap();
    assert!(!kept.template && kept.keys.join(",") == "PORT", "a file written by hand is read, and still has no template: {kept:?}");
}

#[test]
fn env_refuses_a_template_it_cannot_inject() {
    let fake = machine();
    without_op(&fake);
    let ctx = context(&fake, "");

    let error = project_env(&ctx, "flyleaf", "web", false).unwrap_err();

    let failure = refusal(&error);
    assert!(
        failure.code == ErrorCode::BadRequest && failure.fix.contains("tool.1password"),
        "want a bad_request that names the module to install, got {failure:?}"
    );
}

#[test]
fn env_says_whether_the_repository_versions_a_template() {
    let fake = machine();
    let ctx = context(&fake, TOKEN);

    let written = project_env(&ctx, "flyleaf", "web", false).unwrap();
    let read = project_env(&ctx, "flyleaf", "web", false).unwrap();

    assert!(written.template && read.template, "the template is there whether the file was written or read: {written:?} {read:?}");
}

#[test]
fn env_refuses_an_unknown_project() {
    let fake = machine();
    let ctx = context(&fake, "");

    let error = project_env(&ctx, "ghost", "", false).unwrap_err();
    assert_eq!(refusal(&error).code, ErrorCode::ProjectNotFound, "want project_not_found");

    let error = project_env(&ctx, "flyleaf", "ghost", false).unwrap_err();
    assert_eq!(refusal(&error).code, ErrorCode::ProjectNotFound, "an unknown process is refused the same way");
}

#[test]
fn env_without_a_process_writes_at_the_root() {
    let fake = machine();
    fake.lock().files.insert(format!("{ROOT}/{EXAMPLE_NAME}"), EXAMPLE.as_bytes().to_vec());
    let ctx = context(&fake, "");

    let result = project_env(&ctx, "flyleaf", "", false).unwrap();
    assert_eq!(result.path, format!("{ROOT}/{TARGET_NAME}"));
}

const EXPORTED: &str = "DATABASE_URL='postgres://dev:motdepasse@127.0.0.1/flyleaf'\nAUTH_SECRET='au-secret'\n";

/// A repository that names an Infisical project at its root, on a machine whose identity is configured and that has no op.
fn infisical_machine() -> FakeSys {
    let fake = machine();
    without_op(&fake);

    {
        let mut state = fake.lock();
        state.files.remove(&format!("{HOME}/{TEMPLATE_NAME}"));
        state.files.insert(
            format!("{ROOT}/.infisical.json"),
            br#"{"workspaceId":"63ee5410a45f7a1ed39ba118","defaultEnvironment":"dev"}"#.to_vec(),
        );
        state.files.insert(infisical::BIN_PATH.into(), b"binary".to_vec());
        state.files.insert(
            env::PATH.into(),
            format!(
                "INFISICAL_UNIVERSAL_AUTH_CLIENT_ID=client\nINFISICAL_UNIVERSAL_AUTH_CLIENT_SECRET={TOKEN}\nINFISICAL_DOMAIN=https://app.infisical.com\n"
            )
            .into_bytes(),
        );
        state.answer("infisical login", "access-token");
        state.answer("secrets export", EXPORTED);
    }

    fake
}

fn root_target() -> String {
    format!("{ROOT}/{TARGET_NAME}")
}

#[test]
fn env_exports_from_infisical_when_the_repository_names_a_project() {
    let fake = infisical_machine();
    let ctx = context(&fake, "");

    let result = project_env(&ctx, "flyleaf", "web", false).unwrap();
    assert!(
        result.path == root_target() && result.written && result.template && result.keys.join(",") == "DATABASE_URL,AUTH_SECRET",
        "the project's file at the root is the environment's home: {result:?}"
    );

    let (mode, _) = mode_and_owner(&fake, &root_target());
    assert!(text(&fake, &root_target()) == EXPORTED && mode == Some(0o600), "unexpected file ({mode:?}):\n{}", text(&fake, &root_target()));

    let Some(call) = calls(&fake).into_iter().find(|call| call.line().contains("secrets export")) else {
        panic!("infisical never exported: {:?}", fake.commands());
    };

    assert!(
        call.dir == ROOT && call.env.contains(&"INFISICAL_PROJECT_ID=63ee5410a45f7a1ed39ba118".to_string()),
        "the CLI runs beside its file, the project handed over: {call:?}"
    );
}

#[test]
fn env_prefers_the_one_password_template_when_both_are_versioned() {
    let fake = infisical_machine();

    {
        let mut state = fake.lock();
        state.packages.insert(PKG.into(), "2.32.0".into());
        state.files.insert(format!("{ROOT}/{TEMPLATE_NAME}"), b"DATABASE_URL={{ op://{{OP_VAULT}}/{{OP_ITEM}}/url }}\n".to_vec());
    }

    let ctx = context(&fake, TOKEN);

    project_env(&ctx, "flyleaf", "web", false).unwrap();

    assert_eq!(text(&fake, &root_target()), INJECTED, "op inject runs first");
}

#[test]
fn env_falls_back_on_the_example_when_infisical_does_not_answer() {
    let fake = infisical_machine();

    {
        let mut state = fake.lock();
        state.answers.remove("secrets export");
        state.refuse("secrets export", "");
        state.files.insert(format!("{ROOT}/{EXAMPLE_NAME}"), EXAMPLE.as_bytes().to_vec());
    }

    let ctx = context(&fake, "");

    let result = project_env(&ctx, "flyleaf", "web", false).unwrap();
    assert!(result.written && text(&fake, &root_target()) == EXAMPLE, "the example is the fallback: {result:?}");

    {
        let mut state = fake.lock();
        state.files.remove(&format!("{ROOT}/{EXAMPLE_NAME}"));
        state.files.remove(&root_target());
    }

    let error = project_env(&ctx, "flyleaf", "web", false).unwrap_err();

    let failure = refusal(&error);
    assert!(
        failure.code == ErrorCode::Internal && !failure.fix.is_empty(),
        "without an example the refusal says what to check, got {failure:?}"
    );
}

#[test]
fn env_refuses_an_infisical_project_it_cannot_export() {
    let fake = infisical_machine();
    fake.lock().files.remove(infisical::BIN_PATH);
    let ctx = context(&fake, "");

    let error = project_env(&ctx, "flyleaf", "web", false).unwrap_err();

    let failure = refusal(&error);
    assert!(
        failure.code == ErrorCode::BadRequest && failure.fix.contains("tool.infisical"),
        "want a bad_request that names the module to install, got {failure:?}"
    );
}

#[test]
fn env_refuses_an_infisical_file_that_names_no_project() {
    let fake = infisical_machine();
    fake.lock().files.insert(format!("{ROOT}/.infisical.json"), br#"{"defaultEnvironment":"dev"}"#.to_vec());
    let ctx = context(&fake, "");

    let error = project_env(&ctx, "flyleaf", "web", false).unwrap_err();

    let failure = refusal(&error);
    assert!(
        failure.code == ErrorCode::BadRequest && failure.fix.contains("infisical init"),
        "want a bad_request that says how to name the project, got {failure:?}"
    );

    for line in fake.commands() {
        assert!(!line.contains("infisical"), "nothing is asked of Infisical without a project: {line}");
    }
}

#[test]
fn login_asks_op_whoami_with_the_token_the_machine_holds() {
    let bare = machine();

    let got = Module.login(&context(&bare, "")).unwrap();
    assert!(got.state == LoginState::SignedOut && !got.fix.is_empty(), "without a token the login is signed out with a fix: {got:?}");

    for line in bare.commands() {
        assert!(!line.contains("whoami"), "op whoami ran without a token: {line}");
    }

    let fake = configured_machine();
    fake.lock().answer("op whoami", r#"{"url":"https://flyleaf.1password.com","user_type":"SERVICE_ACCOUNT","account_uuid":"A"}"#);

    let got = Module.login(&context(&fake, ""));
    assert_eq!(got, Some(Login { state: LoginState::SignedIn, account: "flyleaf.1password.com".into(), ..Login::default() }));

    let last = last_call(&fake);
    assert!(
        last.user == shell::USER && last.env.contains(&format!("{ENV_KEY}={TOKEN}")) && !last.line().contains(TOKEN),
        "the token travels in the environment alone: {last:?}"
    );

    let refused = configured_machine();
    refused.lock().refuse("op whoami", "");

    let got = Module.login(&context(&refused, "")).unwrap();
    assert!(got.state == LoginState::Unknown && !got.fix.is_empty(), "a token the account does not answer is unknown, with a fix: {got:?}");
}
