use contract::StepStatus;
use modtest::{DOWNLOADED, FakeSys, Options, digest, new_context};
use modules::Context;
use modules::download::{self, DIR, GitHubRelease};

const DESTINATION: &str = "/usr/local/bin/tool";

const RELEASE: GitHubRelease = GitHubRelease { repo: "acme/tool", program: "tool", checksums: "checksums.txt", asset: tool_asset };

fn tool_asset(version: &str) -> String {
    format!("tool_{version}_linux.tar.gz")
}

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { module: "tool.demo".into(), ..Options::default() })
}

fn publish(fake: &FakeSys, listed: &str) {
    let mut state = fake.lock();
    state.answer("releases/latest/download/checksums.txt", "https://github.com/acme/tool/releases/download/v2.0.1/checksums.txt");
    state.answer("v2.0.1/checksums.txt", &format!("{}  {listed}\n", digest(DOWNLOADED)));
}

fn installed(fake: &FakeSys) -> bool {
    fake.lock().files.contains_key(DESTINATION)
}

#[test]
fn github_release_installs_the_checked_program_and_skips_on_replay() {
    let fake = FakeSys::new();
    publish(&fake, "tool_2.0.1_linux.tar.gz");
    fake.lock().archives.insert(format!("{DIR}/tool_2.0.1_linux.tar.gz"), vec!["tool".into()]);
    let ctx = context(&fake);

    RELEASE.install_step(&ctx, "tool.demo", DESTINATION).unwrap();

    let mode = fake.lock().modes.get(DESTINATION).copied();
    assert!(
        mode == Some(0o755) && download::recorded(&ctx, "tool.demo") == "2.0.1",
        "mode {mode:?}, recorded {:?}",
        download::recorded(&ctx, "tool.demo")
    );

    let replay = context(&fake);
    RELEASE.install_step(&replay, "tool.demo", DESTINATION).unwrap();

    let events = replay.events();
    assert_eq!(events.last().map(|event| event.status), Some(StepStatus::Skip), "replay = {events:?}");
}

#[test]
fn github_release_refuses_an_archive_whose_digest_is_not_published() {
    let fake = FakeSys::new();
    publish(&fake, "tool_2.0.1_linux_arm64.tar.gz");
    let ctx = context(&fake);

    let refused = RELEASE.install_step(&ctx, "tool.demo", DESTINATION).unwrap_err();
    assert!(refused.to_string().contains("tool_2.0.1_linux.tar.gz"), "install = {refused}, want the unpublished archive named");

    assert!(!installed(&fake), "nothing is installed without a published digest");
}

#[test]
fn github_release_falls_back_to_the_digest_github_computes() {
    let bare = GitHubRelease { checksums: "", ..RELEASE };
    let fake = FakeSys::new();
    fake.lock().answer(
        "api.github.com/repos/acme/tool/releases/tags/v2.0.1",
        &format!(r#"{{"assets":[{{"name":"tool_2.0.1_linux.tar.gz","digest":"sha256:{}"}}]}}"#, digest(DOWNLOADED)),
    );
    let ctx = context(&fake);

    assert_eq!(bare.digest(&ctx, "2.0.1", "tool_2.0.1_linux.tar.gz").unwrap(), digest(DOWNLOADED));
    assert!(bare.digest(&ctx, "2.0.1", "tool_2.0.1_darwin.tar.gz").is_err(), "an asset GitHub says nothing of has no digest");
}

#[test]
fn github_release_upgrades_only_when_a_newer_version_is_out() {
    let fake = FakeSys::new();
    publish(&fake, "tool_2.0.1_linux.tar.gz");
    fake.lock().archives.insert(format!("{DIR}/tool_2.0.1_linux.tar.gz"), vec!["tool".into()]);
    let ctx = context(&fake);

    RELEASE.upgrade_step(&ctx, "tool.demo", DESTINATION).unwrap();
    assert!(!installed(&fake), "nothing recorded, nothing to upgrade");

    download::record(&ctx, "tool.demo", "2.0.0").unwrap();
    RELEASE.upgrade_step(&ctx, "tool.demo", DESTINATION).unwrap();
    assert_eq!(download::recorded(&ctx, "tool.demo"), "2.0.1");

    RELEASE.remove_step(&ctx, "tool.demo", DESTINATION).unwrap();
    assert!(!installed(&fake) && download::recorded(&ctx, "tool.demo").is_empty(), "remove takes the program and the record back");
}
