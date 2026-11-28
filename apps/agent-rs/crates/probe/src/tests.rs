use fixture::{AGENT_PLACEHOLDER, Fixture, NETSTAT_OUTPUT, bare_ubuntu, unreadable};

use super::*;

mod fixture;
mod parse;
mod script;
mod transcript;
mod verdict;

fn probe_fixture(fixture: &Fixture) -> ProbeResult {
    let root = tempfile::tempdir().unwrap();

    run(&fixture.options(&root.path().to_string_lossy()))
}

fn port(number: i64, process: &str) -> Port {
    Port { port: number, process: process.into() }
}

fn managed_fixture() -> Fixture {
    let mut fixture = bare_ubuntu();
    fixture.agent = "0.2.0".into();
    fixture.files.insert(
        "/var/lib/pupitre/report.json".into(),
        r#"{"modules":[{"id":"core.system","status":"ok","steps":[]}],"failed":[],"warned":[]}"#.into(),
    );

    fixture
}

/// Decision 0015: sudo wants dev's password for everything but `pupitred serve` and `pupitred binary install`.
fn secured_fixture() -> Fixture {
    let mut fixture = managed_fixture();
    fixture.failing_lines = vec!["sudo -n true".into(), format!("sudo -n {AGENT_PLACEHOLDER} version")];

    fixture
}

fn occupied_fixture() -> Fixture {
    let mut fixture = bare_ubuntu();
    fixture.dirs = vec!["/var/lib/docker".into(), "/usr/local/psa".into()];
    fixture
        .files
        .get_mut("/etc/passwd")
        .unwrap()
        .push_str("alice:x:1001:1001::/home/alice:/bin/zsh\nbob:x:1002:1002::/home/bob:/bin/bash\n");
    fixture.replies.insert(
        "ss -ltnp".into(),
        r#"State  Recv-Q Send-Q     Local Address:Port  Peer Address:Port Process
LISTEN 0      128              0.0.0.0:22         0.0.0.0:*     users:(("sshd",pid=901,fd=3))
LISTEN 0      511              0.0.0.0:80         0.0.0.0:*     users:(("nginx",pid=1042,fd=6))
LISTEN 0      511              0.0.0.0:443        0.0.0.0:*
LISTEN 0      70             127.0.0.1:33060      0.0.0.0:*
"#
        .into(),
    );

    fixture
}

fn debian_fixture() -> Fixture {
    let mut fixture = bare_ubuntu();
    fixture.files.insert("/etc/os-release".into(), "PRETTY_NAME=\"Debian GNU/Linux 12 (bookworm)\"\nID=debian\nVERSION_ID=\"12\"\n".into());
    fixture.replies.insert("uname -m".into(), "i686\n".into());
    fixture.failing = vec!["sudo".into()];

    fixture
}

fn netstat_fixture() -> Fixture {
    let mut fixture = bare_ubuntu();
    fixture.absent = vec!["ss".into(), "free".into()];
    fixture.replies.insert("netstat -ltnp".into(), NETSTAT_OUTPUT.into());

    fixture
}

fn assert_contract(raw: &[u8]) {
    let value = contract::decode(raw).unwrap_or_else(|error| panic!("probe output is not JSON: {error}\n{}", String::from_utf8_lossy(raw)));

    if let Err(error) = contract::validate("ProbeResult", &value) {
        panic!("probe output violates ProbeResult: {error:?}\n{}", String::from_utf8_lossy(raw));
    }
}

#[test]
fn bare_ubuntu_reads_the_whole_machine() {
    let result = probe_fixture(&bare_ubuntu());

    assert_eq!((result.os.as_str(), result.version.as_str(), result.arch.as_str()), ("ubuntu", "24.04", "amd64"));
    assert_eq!(result.ram_mb, 7938, "the total of free -b in mebibytes");
    assert_eq!(result.disk_free_gb, Decimal("40.0".into()));
    assert!(result.sudo && !result.docker && result.panel.is_none() && result.agent_version.is_none(), "unexpected machine {result:?}");
    assert_eq!(result.ports, [port(22, "sshd")]);
    assert!(result.installed_modules.is_empty());
    assert_eq!(result.verdict.kind, KIND_BARE);
}

#[test]
fn ubuntu_with_docker_and_a_site_on_eighty_is_occupied() {
    let mut fixture = bare_ubuntu();
    fixture.dirs = vec!["/var/lib/docker".into()];
    fixture.files.insert("/usr/bin/docker".into(), "binary\n".into());
    fixture.replies.insert(
        "ss -ltnp".into(),
        r#"State  Recv-Q Send-Q     Local Address:Port  Peer Address:Port Process
LISTEN 0      128              0.0.0.0:22         0.0.0.0:*     users:(("sshd",pid=901,fd=3))
LISTEN 0      511              0.0.0.0:80         0.0.0.0:*     users:(("nginx",pid=1042,fd=6))
LISTEN 0      511                 [::]:80            [::]:*     users:(("nginx",pid=1042,fd=7))
"#
        .into(),
    );

    i18n::isolated(|| {
        let result = probe_fixture(&fixture);

        assert!(result.docker, "docker must be seen");
        assert_eq!(result.ports, [port(22, "sshd"), port(80, "nginx")]);
        assert!(result.verdict.kind == KIND_OCCUPIED && result.verdict.level == LEVEL_WARNING, "{:?}", result.verdict);

        let reasons = result.verdict.reasons.join("\n");
        assert!(
            reasons.contains("Docker") && reasons.contains("Port 80") && reasons.contains("nginx"),
            "what would be touched:\n{reasons}"
        );
    });
}

#[test]
fn debian_is_incompatible() {
    let mut fixture = bare_ubuntu();
    fixture.files.insert("/etc/os-release".into(), "PRETTY_NAME=\"Debian GNU/Linux 12 (bookworm)\"\nID=debian\nVERSION_ID=\"12\"\n".into());

    let result = probe_fixture(&fixture);

    assert_eq!((result.os.as_str(), result.version.as_str()), ("debian", "12"));
    assert!(result.verdict.kind == KIND_INCOMPATIBLE && result.verdict.level == LEVEL_BLOCKED, "{:?}", result.verdict);
    assert!(result.verdict.reasons[0].contains("debian 12") && result.verdict.fixes.len() == 1, "{:?}", result.verdict);
}

#[test]
fn managed_machine_reads_the_agent_and_its_modules() {
    let mut fixture = bare_ubuntu();
    fixture.agent = "0.1.0".into();
    fixture.files.insert(
        "/var/lib/pupitre/report.json".into(),
        r#"{"modules":[{"id":"core.system","status":"ok","steps":[]},{"id":"core.hardening","status":"ok","steps":[]}],"failed":[],"warned":[]}"#.into(),
    );

    let result = probe_fixture(&fixture);

    assert_eq!(result.agent_version.as_deref(), Some("0.1.0"));
    assert_eq!(result.installed_modules, ["core.system", "core.hardening"]);
    assert!(result.verdict.kind == KIND_MANAGED && result.verdict.up_to_date == Some(false), "{:?}", result.verdict);
}

#[test]
fn without_passwordless_sudo_the_machine_is_blocked() {
    let mut fixture = bare_ubuntu();
    fixture.failing = vec!["sudo".into()];

    let result = probe_fixture(&fixture);

    assert!(!result.sudo && result.verdict.kind == KIND_INCOMPATIBLE, "sudo = {}, verdict = {:?}", result.sudo, result.verdict);
}

#[test]
fn ports_fall_back_to_netstat() {
    let mut fixture = bare_ubuntu();
    fixture.absent = vec!["ss".into()];
    fixture.replies.insert("netstat -ltnp".into(), NETSTAT_OUTPUT.into());

    assert_eq!(probe_fixture(&fixture).ports, [port(22, "sshd"), port(443, "nginx"), port(3306, "")]);
}

#[test]
fn memory_falls_back_to_meminfo() {
    let mut fixture = bare_ubuntu();
    fixture.absent = vec!["free".into(), "netstat".into()];

    assert_eq!(probe_fixture(&fixture).ram_mb, 7938, "the MemTotal of /proc/meminfo");
}

#[test]
fn panels_are_detected_by_their_directory() {
    for (dir, want) in
        [("/usr/local/cpanel", "cPanel"), ("/usr/local/psa", "Plesk"), ("/etc/cloudpanel", "CloudPanel"), ("/www/server/panel", "aaPanel")]
    {
        let mut fixture = bare_ubuntu();
        fixture.dirs = vec![dir.into()];

        let result = probe_fixture(&fixture);

        assert_eq!(result.panel.as_deref(), Some(want), "{dir}");
        assert_eq!(result.verdict.kind, KIND_OCCUPIED, "{dir} must occupy the machine");
    }
}

#[test]
fn unreadable_machine_still_answers() {
    let result = probe_fixture(&unreadable());

    assert!(result.verdict.kind == KIND_INCOMPATIBLE && !result.verdict.reasons.is_empty(), "{:?}", result.verdict);

    let raw = String::from_utf8(result.json()).unwrap();
    assert!(raw.contains(r#""ports":[]"#) && raw.contains(r#""installed_modules":[]"#), "empty lists, never null: {raw}");
    assert!(raw.contains(r#""disk_free_gb":0.0,"#), "a number with one decimal: {raw}");
}

#[test]
fn result_is_valid_against_the_contract() {
    for fixture in [bare_ubuntu(), managed_fixture()] {
        assert_contract(&probe_fixture(&fixture).json());
    }
}

#[test]
fn a_dev_whom_sudo_lets_run_pupitred_alone_still_drives_the_machine() {
    let result = probe_fixture(&secured_fixture());

    assert!(result.sudo && result.verdict.kind == KIND_MANAGED, "sudo = {}, verdict = {:?}", result.sudo, result.verdict);
}

/// Without an agent there is nothing sudo lets through: a password-only account cannot install one.
#[test]
fn a_password_only_sudo_without_an_agent_is_blocked() {
    let mut fixture = bare_ubuntu();
    fixture.failing_lines = vec!["sudo -n true".into()];

    let result = probe_fixture(&fixture);

    assert!(!result.sudo && result.verdict.kind == KIND_INCOMPATIBLE, "sudo = {}, verdict = {:?}", result.sudo, result.verdict);
}

#[test]
fn a_decimal_reads_back_quoted_or_bare() {
    let read: ProbeResult = serde_json::from_str(r#"{"disk_free_gb": 40.0, "verdict": {}}"#).unwrap();
    let quoted: ProbeResult = serde_json::from_str(r#"{"disk_free_gb": "1.5"}"#).unwrap();

    assert_eq!((read.disk_free_gb.0.as_str(), quoted.disk_free_gb.0.as_str()), ("40.0", "1.5"));
    assert_eq!(parent("/home/dev/projects"), "/home/dev");
    assert_eq!(parent("/home/dev/projects/"), "/home/dev/projects");
    assert_eq!(parent("/home"), "/");
    assert_eq!(parent("home"), ".");
}
