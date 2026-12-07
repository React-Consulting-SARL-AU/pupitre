use contract::{Login, LoginState};
use modtest::{DOWNLOADED, FakeSys, Options, digest, new_context};
use modules::{Account, Context, Module as _, download};
use runtime::shell;

use super::manifest::manifest;
use super::module::CONFIG_DIR;
use super::native::{DATA_DIR, POINTER_PATH, installed_version};
use super::{BIN_PATH, ID, Module, PROGRAM};
use crate::agents::{PROJECTS_DIR, SKILLS_DIR};
use crate::testing::{commands, every_step_skipped, laid, no_step_failed, present, step_error, text, untouched_by};

const VERSION: &str = "1.18.30";
const NEWER: &str = "1.19.0";
const RELEASE: &str = "api.github.com/repos/anomalyco/opencode/releases/latest";

fn release_document(version: &str, digest: &str) -> String {
    let assets: Vec<String> = ["opencode-linux-x64.tar.gz", "opencode-linux-x64-baseline.tar.gz", "opencode-linux-arm64.tar.gz", "opencode-darwin-arm64.zip"]
        .iter()
        .map(|name| {
            format!(r#"{{"name":"{name}","digest":"sha256:{digest}","browser_download_url":"https://github.com/anomalyco/opencode/releases/download/v{version}/{name}"}}"#)
        })
        .collect();

    format!(r#"{{"tag_name":"v{version}","assets":[{}]}}"#, assets.join(","))
}

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), ..Options::default() })
}

fn machine(published: &str) -> FakeSys {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.users.insert("dev".into(), "/home/dev".into());
        state.files.insert("/proc/cpuinfo".into(), b"flags : fpu avx avx2 sse4_2\n".to_vec());
        state.answer(RELEASE, &release_document(published, &digest(DOWNLOADED)));

        for version in [VERSION, NEWER] {
            state.archives.insert(format!("{}/{PROGRAM}-{version}.tar.gz", download::DIR), vec![PROGRAM.into()]);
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

#[test]
fn first_install_lays_down_the_binary_the_context_and_the_skills() {
    let fake = machine(VERSION);

    install(&fake);

    assert!(laid(&fake, BIN_PATH), "the binary must land on ~/.local/bin");

    let owner = fake.lock().owners.get(BIN_PATH).cloned().unwrap_or_default();
    assert_eq!(owner, "dev:dev", "the binary belongs to dev");

    assert_eq!(text(&fake, POINTER_PATH).trim(), VERSION, "the pointer must record {VERSION}");

    let written = text(&fake, &format!("{CONFIG_DIR}/AGENTS.md"));
    assert!(written.contains(PROJECTS_DIR) && written.contains(SKILLS_DIR), "the machine context must name the folders:\n{written}");

    for path in [format!("{SKILLS_DIR}/ppt-project-env/SKILL.md"), format!("{CONFIG_DIR}/skills/ppt-ship/SKILL.md")] {
        assert!(laid(&fake, &path), "{path} was not laid down");
    }

    let staged: Vec<String> = fake.lock().files.keys().filter(|path| path.starts_with(download::DIR)).cloned().collect();
    assert!(staged.is_empty(), "{staged:?} was left in the staging folder");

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
fn a_wrong_digest_is_refused() {
    let fake = machine(VERSION);
    fake.lock().answer(RELEASE, &release_document(VERSION, &"0".repeat(64)));

    assert!(Module.install(&context(&fake)).is_err(), "a download whose digest is not the published one must be refused");
    assert!(!present(&fake, BIN_PATH), "nothing must be installed");
}

#[test]
fn a_machine_without_avx2_gets_the_baseline_build() {
    let fake = machine(VERSION);
    fake.lock().files.insert("/proc/cpuinfo".into(), b"flags : fpu sse4_2\n".to_vec());

    install(&fake);

    let run = commands(&fake);
    assert!(!run.contains("opencode-linux-x64.tar.gz"), "the AVX2 build was fetched:\n{run}");
}

#[test]
fn upgrade_replaces_the_binary_and_the_pointer() {
    let fake = machine(VERSION);
    install(&fake);

    fake.lock().answer(RELEASE, &release_document(NEWER, &digest(DOWNLOADED)));

    Module.upgrade(&context(&fake)).unwrap();

    assert_eq!(installed_version(&context(&fake)), NEWER);
}

#[test]
fn uninstall_keeps_the_credentials_and_the_sessions() {
    let fake = machine(VERSION);
    install(&fake);

    let kept = [format!("{DATA_DIR}/auth.json"), format!("{CONFIG_DIR}/opencode.json")];
    for path in &kept {
        fake.lock().files.insert(path.clone(), b"{}".to_vec());
    }

    Module.uninstall(&context(&fake)).unwrap();

    for gone in [BIN_PATH.to_string(), POINTER_PATH.into(), format!("{CONFIG_DIR}/AGENTS.md")] {
        assert!(!present(&fake, &gone), "{gone} must go");
    }

    for path in &kept {
        assert!(present(&fake, path), "{path} is the client's");
    }

    assert!(!text(&fake, shell::ENV_PATH).contains(ID), "the path block must go with the binary");
}

#[test]
fn failed_install_carries_its_replay_command() {
    let fake = machine(VERSION);
    fake.lock().fail_program("tar", "tar: Unexpected EOF in archive");

    let refused = Module.install(&context(&fake)).unwrap_err();
    assert_eq!(step_error(&refused).replay, format!("sudo pupitred install --only={ID}"));
}

#[test]
fn login_reads_what_opencode_auth_list_says() {
    let cases = [
        (
            "\n┌  Credentials \x1b[90m~/.local/share/opencode/auth.json\x1b[0m\n│\n●  Anthropic \x1b[90moauth\x1b[0m\n●  OpenAI \x1b[90mapi\x1b[0m\n│\n└  2 credentials\n",
            Login { state: LoginState::SignedIn, account: "Anthropic, OpenAI".into(), ..Login::default() },
        ),
        (
            "┌  Credentials ~/.local/share/opencode/auth.json\n●  GitHub Copilot oauth\n└  1 credential\n\n┌  Environment\n●  Anthropic ANTHROPIC_API_KEY\n└  1 environment variable\n",
            Login { state: LoginState::SignedIn, account: "GitHub Copilot".into(), ..Login::default() },
        ),
        (
            "┌  Credentials ~/.local/share/opencode/auth.json\n└  0 credentials\n",
            Login {
                state: LoginState::SignedOut,
                fix: "Open a terminal on this server and run opencode auth login: pick the provider, then the subscription or the key that goes with it.".into(),
                ..Login::default()
            },
        ),
        (
            "",
            Login {
                state: LoginState::Unknown,
                fix: "OpenCode did not answer its own check: read this service again in a moment, or run opencode auth list in a terminal on this server.".into(),
                ..Login::default()
            },
        ),
    ];

    for (answer, want) in cases {
        let fake = machine(VERSION);
        fake.lock().answer("opencode auth list", answer);

        assert_eq!(Module.login(&context(&fake)), Some(want), "answer {answer:?}");
    }
}
