use contract::{Login, LoginState};
use modtest::{FakeSys, Options, new_context};
use modules::{Account, Context, Module as _, download};
use runtime::shell;

use super::manifest::manifest;
use super::module::CONFIG_DIR;
use super::native::{binary_path, installed_version};
use super::{BIN_PATH, ID, LEGACY_PATH, Module, PROGRAM};
use crate::agents::SKILLS_DIR;
use crate::testing::{every_step_skipped, laid, no_step_failed, present, step_error, text, untouched_by};

const VERSION: &str = "2026.09.10-fd3934a";
const NEWER: &str = "2026.09.20-0badc0de";

fn installer(version: &str) -> String {
    format!("#!/usr/bin/env bash\nDOWNLOAD_URL=\"https://downloads.cursor.com/lab/{version}/${{OS}}/${{ARCH}}/agent-cli-package.tar.gz\"\n")
}

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), ..Options::default() })
}

fn machine(published: &str) -> FakeSys {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.users.insert("dev".into(), "/home/dev".into());
        state.answer("cursor.com/install", &installer(published));

        for version in [VERSION, NEWER] {
            state
                .archives
                .insert(format!("{}/{PROGRAM}-{version}.tar.gz", download::DIR), vec![PROGRAM.into(), "node".into(), "index.js".into()]);
        }
    }

    fake
}

fn install(fake: &FakeSys) -> Context {
    let ctx = context(fake);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();
    no_step_failed(&ctx);

    ctx
}

fn link(fake: &FakeSys, name: &str) -> String {
    fake.lock().links.get(name).cloned().unwrap_or_default()
}

/// The tarball lands in dev's folder, so root unpacking it could write through a link planted there.
#[test]
fn the_unchecked_tarball_is_unpacked_by_dev_not_root() {
    let fake = machine(VERSION);

    install(&fake);

    let unpacks: Vec<String> = fake.lock().commands().into_iter().filter(|command| command.contains("tar -x")).collect();

    assert!(!unpacks.is_empty(), "the tarball was never unpacked");

    for command in unpacks {
        assert!(command.starts_with("(dev) tar -x -z -f - "), "tar must run as dev and read the archive on its standard input: {command}");
    }
}

#[test]
fn first_install_lays_down_the_cli_under_its_version_and_the_skills() {
    let fake = machine(VERSION);

    install(&fake);

    assert!(laid(&fake, &binary_path(VERSION)), "the CLI must be unpacked under its version");

    for name in [BIN_PATH, LEGACY_PATH] {
        assert_eq!(link(&fake, name), binary_path(VERSION), "{name} must point at the versioned binary");
    }

    let owner = fake.lock().owners.get(&binary_path(VERSION)).cloned().unwrap_or_default();
    assert_eq!(owner, "dev:dev", "the CLI belongs to dev");

    for path in [format!("{SKILLS_DIR}/ppt-project-env/SKILL.md"), format!("{CONFIG_DIR}/skills/ppt-ship/SKILL.md")] {
        assert!(laid(&fake, &path), "{path} was not laid down");
    }

    assert!(!present(&fake, &format!("{CONFIG_DIR}/AGENTS.md")), "Cursor reads no global context file, none must be written");

    let env = text(&fake, shell::ENV_PATH);
    assert!(env.contains(shell::LOCAL_BIN), "~/.local/bin must reach the path of every shell:\n{env}");

    let status = Module.status(&context(&fake)).unwrap();
    assert!(status.installed && status.configured && status.version == VERSION, "status = {status:?}");
}

#[test]
fn replay_mutates_nothing() {
    let fake = machine(VERSION);
    install(&fake);

    let ctx = untouched_by(&fake, || install(&fake));

    every_step_skipped(&ctx);
}

#[test]
fn upgrade_takes_the_links_and_drops_the_old_version() {
    let fake = machine(VERSION);
    install(&fake);

    fake.lock().answer("cursor.com/install", &installer(NEWER));

    Module.upgrade(&context(&fake)).unwrap();

    assert_eq!(link(&fake, LEGACY_PATH), binary_path(NEWER), "the link must move to {NEWER}");
    assert!(!present(&fake, &binary_path(VERSION)), "the previous version must go");
    assert_eq!(installed_version(&context(&fake)), NEWER);
}

#[test]
fn uninstall_keeps_the_account_and_the_conversations() {
    let fake = machine(VERSION);
    install(&fake);

    let config = format!("{CONFIG_DIR}/cli-config.json");
    fake.lock().files.insert(config.clone(), b"{}".to_vec());

    Module.uninstall(&context(&fake)).unwrap();

    assert!(!fake.lock().links.contains_key(BIN_PATH), "the link must go");
    assert!(!present(&fake, &binary_path(VERSION)), "the versions folder must go");
    assert!(present(&fake, &config), "~/.cursor is the client's");
    assert!(!text(&fake, shell::ENV_PATH).contains(ID), "the path block must go with the CLI");
}

#[test]
fn failed_install_carries_its_replay_command() {
    let fake = machine(VERSION);
    fake.lock().fail_program("tar", "tar: Unexpected EOF in archive");

    let refused = Module.install(&context(&fake)).unwrap_err();
    assert_eq!(step_error(&refused).replay, format!("sudo pupitred install --only={ID}"));
}

#[test]
fn an_installer_without_version_is_refused() {
    let fake = machine(VERSION);
    fake.lock().answer("cursor.com/install", "#!/usr/bin/env bash\necho nothing\n");

    assert!(Module.install(&context(&fake)).is_err(), "an installer that names no version must fail the step");
}

#[test]
fn login_reads_what_cursor_agent_status_says() {
    let cases = [
        (
            r#"{"status":"authenticated","isAuthenticated":true,"userInfo":{"email":"jordan@example.org"}}"#,
            Login { state: LoginState::SignedIn, account: "jordan@example.org".into(), ..Login::default() },
        ),
        (
            r#"{"status":"authenticated","isAuthenticated":true,"message":"Logged in (unable to fetch user details)"}"#,
            Login { state: LoginState::SignedIn, ..Login::default() },
        ),
        (
            r#"{"status":"unauthenticated","isAuthenticated":false,"message":"Not logged in"}"#,
            Login {
                state: LoginState::SignedOut,
                fix: "Open a terminal on this server and run NO_OPEN_BROWSER=1 cursor-agent login: the URL it prints opens the sign-in in your browser.".into(),
                ..Login::default()
            },
        ),
        (
            "",
            Login {
                state: LoginState::Unknown,
                fix: "Cursor CLI did not answer its own check: read this service again in a moment, or run cursor-agent status in a terminal on this server."
                    .into(),
                ..Login::default()
            },
        ),
    ];

    for (answer, want) in cases {
        let fake = machine(VERSION);
        fake.lock().answer("cursor-agent status --format json", answer);

        assert_eq!(Module.login(&context(&fake)), Some(want), "answer {answer:?}");
    }
}
