use contract::{Login, LoginState, StepStatus};
use modtest::{DOWNLOADED, FakeSys, Options, digest, new_context};
use modules::{Account, Context, Module as _};
use sys::{curl_file, curl_text};

use super::manifest::manifest;
use super::module::CONFIG_DIR;
use super::native::{VERSIONS_DIR, platform};
use super::{BIN_PATH, ID, Module};
use crate::agents::{PROJECTS_DIR, SKILLS_DIR};
use crate::testing::{commands, every_step_skipped, laid, no_step_failed, present, step_error, text, untouched_by};

const LATEST: &str = "2.1.263";

fn download() -> String {
    format!("/home/dev/.claude/downloads/claude-{LATEST}-{}", platform())
}

fn releases(fake: &FakeSys, version: &str, checksum: &str) {
    let mut state = fake.lock();
    state.answer("claude-code-releases/latest", &format!("{version}\n"));
    state.answer(
        &format!("/{version}/manifest.json"),
        &format!(
            r#"{{"platforms":{{"linux-x64":{{"checksum":"{checksum}","size":1}},"linux-arm64":{{"checksum":"{checksum}","size":1}}}}}}"#
        ),
    );
}

fn published(fake: &FakeSys, version: &str) {
    releases(fake, version, &digest(DOWNLOADED));
}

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

fn answers_its_version(fake: &FakeSys) {
    fake.lock().replies.insert("claude".into(), format!("{LATEST} (Claude Code)\n"));
}

#[test]
fn first_install_lays_down_the_cli_the_context_and_the_skills() {
    let fake = FakeSys::new();
    published(&fake, LATEST);

    install(&fake);

    let owners = fake.lock().owners.clone();
    assert!(
        laid(&fake, BIN_PATH) && owners.get(BIN_PATH).map(String::as_str) == Some("dev:dev"),
        "the CLI must be laid down for dev: {owners:?}"
    );

    let run = commands(&fake);
    let releases = "https://downloads.claude.ai/claude-code-releases";

    for want in [
        format!("(dev) {}", curl_text(&[format!("{releases}/latest")]).join(" ")),
        format!("(dev) {}", curl_text(&[format!("{releases}/2.1.263/manifest.json")]).join(" ")),
        format!("(dev) {}", curl_file(&download(), &format!("{releases}/2.1.263/{}/claude", platform())).join(" ")),
        format!("(dev) sha256sum {}", download()),
        format!("(dev) {} install", download()),
        format!("(dev) rm -f {}", download()),
    ] {
        assert!(run.contains(&want), "command {want:?} not run:\n{run}");
    }

    assert!(!present(&fake, &download()), "the download must not stay behind");

    assert!(
        owners.get("/home/dev/.claude").map(String::as_str) == Some("dev:dev")
            && owners.get("/home/dev/.claude/downloads").map(String::as_str) == Some("dev:dev"),
        "the download folders must belong to dev: {owners:?}"
    );

    let written = text(&fake, &format!("{CONFIG_DIR}/CLAUDE.md"));
    assert!(written.contains(PROJECTS_DIR) && written.contains(SKILLS_DIR), "the machine context must name the folders:\n{written}");

    for path in [
        format!("{CONFIG_DIR}/pupitre/.claude-plugin/marketplace.json"),
        format!("{CONFIG_DIR}/pupitre/ppt/skills/project-env/SKILL.md"),
        format!("{CONFIG_DIR}/pupitre/ppt/skills/ship/SKILL.md"),
        format!("{CONFIG_DIR}/pupitre/ppt/agents/git-shipper.md"),
    ] {
        assert!(laid(&fake, &path), "{path} was not laid down");
    }

    assert!(
        run.contains("(dev) /home/dev/.local/bin/claude plugin install ppt@pupitre --scope user"),
        "the ppt plugin is not installed:\n{run}"
    );

    answers_its_version(&fake);

    let status = Module.status(&context(&fake)).unwrap();
    assert!(status.installed && status.configured && status.version == LATEST, "status = {status:?}");
}

#[test]
fn replay_mutates_nothing() {
    let fake = FakeSys::new();
    published(&fake, LATEST);
    install(&fake);

    let ctx = untouched_by(&fake, || install(&fake));

    every_step_skipped(&ctx);
}

#[test]
fn a_binary_whose_checksum_differs_is_refused_and_removed() {
    let fake = FakeSys::new();
    releases(&fake, LATEST, &"f".repeat(64));

    let refused = Module.install(&context(&fake)).unwrap_err();
    assert!(refused.to_string().contains("checksum"), "expected a checksum refusal, got {refused}");

    assert!(!present(&fake, &download()), "a refused download must not stay behind");
    assert!(!present(&fake, BIN_PATH), "a refused binary must not be installed");
}

#[test]
fn an_answer_that_is_not_a_version_stops_before_any_download() {
    let fake = FakeSys::new();
    fake.lock().answer("claude-code-releases/latest", "<html>blocked</html>\n");

    let refused = Module.install(&context(&fake)).unwrap_err();
    assert!(refused.to_string().contains("instead of a version"), "expected a refusal of the answer, got {refused}");

    assert!(!commands(&fake).contains("-o "), "nothing must be downloaded on a bad version");
}

#[test]
fn upgrade_installs_only_when_a_newer_version_exists() {
    let fake = FakeSys::new();
    published(&fake, LATEST);
    install(&fake);
    answers_its_version(&fake);

    let ctx = context(&fake);
    Module.upgrade(&ctx).unwrap();

    let first = &ctx.events()[0];
    assert!(first.step == "upgrade-cli" && first.status == StepStatus::Skip, "up to date must skip, got {first:?}");

    published(&fake, "2.2.0");

    let ctx = context(&fake);
    Module.upgrade(&ctx).unwrap();

    assert_eq!(ctx.events()[0].status, StepStatus::Ok, "a newer version must install");
    assert!(commands(&fake).contains(&format!("/2.2.0/{}/claude", platform())), "the newer binary was not downloaded");
}

#[test]
fn the_version_is_read_off_the_link_without_starting_the_cli() {
    let fake = FakeSys::new();
    published(&fake, LATEST);
    install(&fake);

    fake.lock().links.insert(BIN_PATH.into(), format!("{VERSIONS_DIR}/versions/{LATEST}"));
    fake.lock().fail_program("claude", "the CLI must not be started for its version");

    let status = Module.status(&context(&fake)).unwrap();
    assert_eq!(status.version, LATEST, "status = {status:?}");
}

#[test]
fn a_binary_that_is_not_a_link_is_asked_its_version() {
    let fake = FakeSys::new();
    published(&fake, LATEST);
    install(&fake);

    fake.lock().links.insert(BIN_PATH.into(), format!("{VERSIONS_DIR}/latest"));
    answers_its_version(&fake);

    let status = Module.status(&context(&fake)).unwrap();
    assert_eq!(status.version, LATEST, "status = {status:?}");
}

#[test]
fn uninstall_removes_the_cli_and_keeps_the_conversations() {
    let fake = FakeSys::new();
    published(&fake, LATEST);
    install(&fake);

    let history = "/home/dev/.claude/history.jsonl";
    let kept_version = format!("{VERSIONS_DIR}/versions/2.1.263");
    fake.lock().files.insert(history.into(), b"kept".to_vec());
    fake.lock().files.insert(kept_version.clone(), b"claude".to_vec());

    Module.uninstall(&context(&fake)).unwrap();

    assert!(!present(&fake, BIN_PATH), "the CLI must go");
    assert!(!present(&fake, &kept_version), "the kept versions must go");
    assert_eq!(text(&fake, history), "kept", "the conversations must stay");
}

#[test]
fn failed_install_carries_its_replay_command() {
    let fake = FakeSys::new();
    fake.lock().fail_program("curl", "curl: (6) Could not resolve host: downloads.claude.ai");

    let refused = Module.install(&context(&fake)).unwrap_err();
    assert_eq!(step_error(&refused).replay, format!("sudo pupitred install --only={ID}"));
}

/// claude auth status prints JSON either way and exits 1 when nobody is signed in.
#[test]
fn login_reads_what_claude_auth_status_says() {
    let cases = [
        (
            r#"{"loggedIn":true,"authMethod":"claude.ai","email":"jordan@example.org","orgName":"Flyleaf"}"#,
            false,
            Login { state: LoginState::SignedIn, account: "jordan@example.org".into(), ..Login::default() },
        ),
        (
            r#"{"loggedIn":true,"authMethod":"console","orgName":"Flyleaf"}"#,
            false,
            Login { state: LoginState::SignedIn, account: "Flyleaf".into(), ..Login::default() },
        ),
        (
            r#"{"loggedIn":false,"authMethod":"none"}"#,
            true,
            Login {
                state: LoginState::SignedOut,
                fix: "Open a terminal on this server and run claude auth login: the URL it prints opens the sign-in in your browser.".into(),
                ..Login::default()
            },
        ),
        (
            "",
            true,
            Login {
                state: LoginState::Unknown,
                fix: "Claude Code did not answer its own check: read this service again in a moment, or run claude auth status in a terminal on this server."
                    .into(),
                ..Login::default()
            },
        ),
    ];

    for (answer, refused, want) in cases {
        let fake = FakeSys::new();

        if refused {
            fake.lock().refuse("claude auth status", answer);
        } else {
            fake.lock().answer("claude auth status", answer);
        }

        assert_eq!(Module.login(&context(&fake)), Some(want), "answer {answer:?}");

        let state = fake.lock();
        let last = state.calls.last().unwrap();
        assert!(
            last.user == "dev" && last.argv.join(" ") == "claude auth status",
            "the check runs as dev on the CLI's own command: {last:?}"
        );
    }
}
