use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use contract::{Login, LoginState};
use modtest::{FakeSys, Options, new_context};
use modules::{Account, Context, Module as _};
use runtime::mise;

use super::manifest::manifest;
use super::module::{AUTH_PATH, CLI, CONFIG_DIR};
use super::{ID, Module};
use crate::agents::{PROJECTS_DIR, SKILLS_DIR};
use crate::testing::{every_step_skipped, laid, no_step_failed, step_error, text, untouched_by};

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), ..Options::default() })
}

fn install(fake: &FakeSys) -> Context {
    let ctx = context(fake);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();
    no_step_failed(&ctx);

    ctx
}

#[test]
fn first_install_lays_down_the_cli_the_context_and_the_skills() {
    let fake = FakeSys::new();

    install(&fake);

    let tools = fake.lock().tools.clone();
    assert!(tools.get(CLI.tool).is_some_and(|version| !version.is_empty()), "the CLI must be installed by mise: {tools:?}");

    let written = text(&fake, &format!("{CONFIG_DIR}/AGENTS.md"));
    assert!(written.contains(PROJECTS_DIR) && written.contains(SKILLS_DIR), "the machine context must name the folders:\n{written}");

    for path in [
        format!("{SKILLS_DIR}/ppt-project-env/SKILL.md"),
        format!("{SKILLS_DIR}/ppt-ship/SKILL.md"),
        format!("{CONFIG_DIR}/skills/ppt-project-env/SKILL.md"),
    ] {
        assert!(laid(&fake, &path), "{path} was not laid down");
    }

    let status = Module.status(&context(&fake)).unwrap();
    assert!(status.installed && status.configured, "status = {status:?}");
}

#[test]
fn replay_mutates_nothing() {
    let fake = FakeSys::new();
    install(&fake);

    let ctx = untouched_by(&fake, || install(&fake));

    every_step_skipped(&ctx);
}

#[test]
fn failed_install_carries_its_replay_command() {
    let fake = FakeSys::new();
    fake.lock().files.insert(mise::PATH.into(), b"mise".to_vec());
    fake.lock().fail_program("mise", "mise: npm backend unavailable");

    let refused = Module.install(&context(&fake)).unwrap_err();
    assert_eq!(step_error(&refused).replay, format!("sudo pupitred install --only={ID}"));
}

fn identity_token(email: &str) -> String {
    let payload = URL_SAFE_NO_PAD.encode(format!(r#"{{"email":"{email}","sub":"user"}}"#));

    format!("eyJhbGciOiJSUzI1NiJ9.{payload}.signature")
}

#[test]
fn login_reads_what_codex_login_status_says() {
    let cases = [
        (
            "Logged in using ChatGPT\n",
            false,
            format!(r#"{{"auth_mode":"chatgpt","tokens":{{"id_token":"{}","access_token":"x"}}}}"#, identity_token("jordan@example.org")),
            Login { state: LoginState::SignedIn, account: "jordan@example.org".into(), ..Login::default() },
        ),
        (
            "Logged in using API key\n",
            false,
            r#"{"auth_mode":"apikey","OPENAI_API_KEY":"sk-test"}"#.to_string(),
            Login { state: LoginState::SignedIn, ..Login::default() },
        ),
        (
            "Not logged in\n",
            true,
            String::new(),
            Login {
                state: LoginState::SignedOut,
                fix: "Open a terminal on this server and run codex login --device-auth: the code it prints goes on the page it names.".into(),
                ..Login::default()
            },
        ),
        (
            "",
            true,
            String::new(),
            Login {
                state: LoginState::Unknown,
                fix: "Codex did not answer its own check: read this service again in a moment, or run codex login status in a terminal on this server.".into(),
                ..Login::default()
            },
        ),
    ];

    for (answer, refused, auth, want) in cases {
        let fake = FakeSys::new();

        if !auth.is_empty() {
            fake.lock().files.insert(AUTH_PATH.into(), auth.into_bytes());
        }

        if refused {
            fake.lock().refuse("codex login status", answer);
        } else {
            fake.lock().answer("codex login status", answer);
        }

        assert_eq!(Module.login(&context(&fake)), Some(want), "answer {answer:?}");

        for line in fake.lock().commands() {
            assert!(!line.contains("sk-test") && !line.contains("eyJ"), "a credential reached a command line: {line}");
        }
    }
}
