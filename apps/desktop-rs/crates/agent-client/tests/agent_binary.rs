// The stand-in for ssh is a shell script.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

use pupitre_agent_client::agent_binary::{
    AgentPayload, BinaryRefusal, SEND_TIMEOUT, SendAgent, agent_install_command, agent_payload,
    carried_release, install_command_as, send_agent_binary, sha256_hex,
};
use tempfile::TempDir;

const AMD64: &str = "binaire amd64";
const ARM64: &str = "binaire arm64";

fn ssh_args() -> Vec<String> {
    vec![
        "-F".to_owned(),
        "/data/ssh/config".to_owned(),
        "pupitre-srv".to_owned(),
    ]
}

fn carried(signed: bool, version: Option<&str>) -> TempDir {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let mut binaries = serde_json::Map::new();

    for (arch, content) in [("amd64", AMD64), ("arm64", ARM64)] {
        let file = format!("pupitred-linux-{arch}");
        std::fs::write(folder.path().join(&file), content)
            .unwrap_or_else(|error| panic!("{error}"));

        let mut entry = serde_json::json!({ "file": file, "sha256": sha256_hex(content.as_bytes()), "bytes": content.len() });
        if signed && arch == "amd64" {
            entry["signature"] = "c2lnbmF0dXJlLWFtZDY0".into();
        }
        binaries.insert(arch.to_owned(), entry);
    }

    let mut manifest = serde_json::json!({ "built_at": "2026-09-04T10:00:00Z", "binaries": binaries, "notes": ["Plus rapide"] });
    if let Some(version) = version {
        manifest["version"] = version.into();
    }
    std::fs::write(folder.path().join("manifest.json"), manifest.to_string())
        .unwrap_or_else(|error| panic!("{error}"));

    folder
}

/// Keeps its last argument and its stdin beside itself, then says `body`.
fn fake_ssh(folder: &Path, body: &str) -> PathBuf {
    let path = folder.join("ssh");
    let kept = folder.display();

    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nfor last; do :; done\nprintf '%s' \"$last\" > '{kept}/command'\ncat > '{kept}/stdin'\n{body}\n"
        ),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    Command::new("chmod")
        .args(["+x", &path.display().to_string()])
        .status()
        .unwrap_or_else(|error| panic!("{error}"));

    path
}

fn kept(folder: &Path, name: &str) -> String {
    std::fs::read_to_string(folder.join(name)).unwrap_or_default()
}

fn send(
    ssh: &Path,
    payload: &AgentPayload,
    user: &str,
    password: Option<&str>,
) -> Result<String, BinaryRefusal> {
    send_agent_binary(&SendAgent {
        ssh,
        args: &ssh_args(),
        payload,
        user,
        password,
        timeout: SEND_TIMEOUT,
    })
    .map(|delivery| delivery.sha256)
}

fn unsigned(content: &str, version: &str) -> AgentPayload {
    AgentPayload {
        arch: "amd64".to_owned(),
        version: version.to_owned(),
        signature: None,
        path: "pupitred".to_owned(),
        sha256: sha256_hex(content.as_bytes()),
        content: content.as_bytes().to_vec(),
    }
}

#[test]
fn the_binary_follows_the_probed_architecture_and_its_checksum() {
    let resources = carried(false, None);

    let arm = agent_payload(resources.path(), "arm64").unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(arm.content, ARM64.as_bytes());
    assert_eq!(arm.sha256, sha256_hex(ARM64.as_bytes()));
    assert_eq!(arm.version, "0.0.0-unreleased");
    assert_eq!(
        agent_payload(resources.path(), "i686"),
        Err(BinaryRefusal::Arch {
            arch: "i686".to_owned()
        })
    );

    let empty = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(
        agent_payload(empty.path(), "amd64").map_err(|refusal| refusal.code()),
        Err("internal")
    );

    std::fs::write(
        resources.path().join("pupitred-linux-amd64"),
        "remplacé après coup",
    )
    .unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(
        agent_payload(resources.path(), "amd64"),
        Err(BinaryRefusal::Checksum {
            file: "pupitred-linux-amd64".to_owned()
        })
    );
}

#[test]
fn root_gets_the_bytes_on_stdin_and_the_received_sum_is_checked() {
    let resources = carried(false, None);
    let payload =
        agent_payload(resources.path(), "amd64").unwrap_or_else(|error| panic!("{error}"));
    let digest = sha256_hex(AMD64.as_bytes());
    let ssh = fake_ssh(
        resources.path(),
        &format!("echo '{digest}  /usr/local/bin/.pupitred.new'"),
    );

    assert_eq!(send(&ssh, &payload, "root", None), Ok(digest));
    assert_eq!(kept(resources.path(), "command"), agent_install_command());
    assert_eq!(kept(resources.path(), "stdin"), AMD64);
    assert!(!agent_install_command().contains('\''));
}

#[test]
fn another_account_goes_through_pupitred_which_checks_the_signature() {
    let resources = carried(true, Some("0.4.0"));
    let payload =
        agent_payload(resources.path(), "amd64").unwrap_or_else(|error| panic!("{error}"));
    let digest = sha256_hex(AMD64.as_bytes());
    let ssh = fake_ssh(
        resources.path(),
        &format!("echo '{digest}  /usr/local/bin/pupitred'"),
    );

    assert!(send(&ssh, &payload, "dev", None).is_ok());

    let line = kept(resources.path(), "command");

    assert_eq!(
        kept(resources.path(), "stdin"),
        format!("{{\"signature\":\"c2lnbmF0dXJlLWFtZDY0\",\"version\":\"0.4.0\"}}\n{AMD64}")
    );
    assert!(line.contains(r#"sudo -n /usr/local/bin/pupitred binary install < "$t""#));
    assert!(!line.contains("c2lnbmF0dXJlLWFtZDY0"));
    assert!(line.contains(r#"[ "$s" -eq 2 ] || exit "$s""#));
    assert!(line.ends_with(&format!(
        r#"tail -n +2 "$t" | sudo -n sh -c '{}'"#,
        agent_install_command()
    )));
}

#[test]
fn a_development_agent_rides_the_line_the_password_opens() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let digest = sha256_hex(b"elf");
    let ssh = fake_ssh(
        folder.path(),
        &format!("echo '{digest}  /usr/local/bin/pupitred'"),
    );

    assert!(
        send(
            &ssh,
            &unsigned("elf", "0.0.0-unreleased"),
            "dev",
            Some("k7mp-q2xw")
        )
        .is_ok()
    );

    let line = kept(folder.path(), "command");

    assert_eq!(
        kept(folder.path(), "stdin"),
        "k7mp-q2xw\n{\"version\":\"0.0.0-unreleased\"}\nelf"
    );
    assert!(line.contains("IFS= read -r p"));
    assert!(line.contains(r#"sudo -n /usr/local/bin/pupitred binary install --privileged < "$t""#));
    assert!(line.contains(r#"{ printf '%s\n' "$p"; cat "$t"; } | sudo -S -p '' /usr/local/bin/pupitred binary install --privileged"#));
    assert!(!line.contains("k7mp"));
}

#[test]
fn a_version_or_signature_that_would_escape_its_quotes_is_never_sent() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let ssh = fake_ssh(folder.path(), "exit 0");

    assert_eq!(install_command_as("dev", "0.4.0'; rm -rf ~; '", None), None);
    assert_eq!(install_command_as("dev", "0.4.0", Some("c2ln'bmF0")), None);
    assert!(send(&ssh, &unsigned("elf", "$(reboot)"), "dev", None).is_err());
    assert!(!folder.path().join("command").exists());
}

#[test]
fn other_bytes_or_a_failed_install_are_named() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let other = sha256_hex(b"autre chose");
    let mismatched = fake_ssh(
        folder.path(),
        &format!("echo '{other}  /usr/local/bin/.pupitred.new'"),
    );

    assert_eq!(
        send(&mismatched, &unsigned("elf", "1.0.0"), "root", None),
        Err(BinaryRefusal::Mismatch)
    );

    let denied = fake_ssh(
        folder.path(),
        "echo \"install: cannot create '/usr/local/bin/.pupitred.new': Permission denied\" >&2; exit 1",
    );

    assert!(matches!(
        send(&denied, &unsigned("elf", "1.0.0"), "root", None),
        Err(BinaryRefusal::Install { detail }) if detail.contains("Permission denied")
    ));
}

#[test]
fn the_carried_release_names_its_version_notes_and_signature() {
    let signed = carried(true, Some("0.4.0"));
    let release = carried_release(signed.path(), "amd64").unwrap_or_else(|| panic!("no release"));

    assert_eq!(release.agent.version, "0.4.0");
    assert_eq!(release.agent.notes, ["Plus rapide"]);
    assert!(release.agent.signed);
    assert_eq!(release.signature.as_deref(), Some("c2lnbmF0dXJlLWFtZDY0"));
    assert_eq!(
        carried_release(signed.path(), "arm64").map(|release| release.agent.signed),
        Some(false)
    );
    assert_eq!(carried_release(carried(false, None).path(), "amd64"), None);
}

#[test]
fn a_bare_agent_build_is_placed_unchecked_and_never_offered_as_an_update() {
    let dist = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));

    std::fs::write(dist.path().join("pupitred-linux-amd64"), AMD64)
        .unwrap_or_else(|error| panic!("{error}"));

    let payload = agent_payload(dist.path(), "amd64").unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(payload.content, AMD64.as_bytes());
    assert_eq!(payload.version, "0.0.0-unreleased");
    assert_eq!(payload.signature, None);
    assert!(agent_payload(dist.path(), "arm64").is_err());
    assert_eq!(carried_release(dist.path(), "amd64"), None);
}
