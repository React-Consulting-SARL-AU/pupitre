use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::ssh_run::{SshCommand, SshRun, last_line, run_ssh};

pub const AGENT_REMOTE_PATH: &str = "/usr/local/bin/pupitred";

const AGENT_STAGING_PATH: &str = "/usr/local/bin/.pupitred.new";

pub const AGENT_MANIFEST: &str = "manifest.json";

/// A repository build carries no release key, so its agent is placed unchecked.
const UNRELEASED: &str = "0.0.0-unreleased";

pub const SEND_TIMEOUT: Duration = Duration::from_secs(180);

/// Renamed over the running binary to dodge ETXTBSY; restarted so the daemon stops reporting the old version.
pub fn agent_install_command() -> String {
    format!(
        "set -e; install -m 755 /dev/stdin {AGENT_STAGING_PATH}; sha256sum {AGENT_STAGING_PATH}; mv -f {AGENT_STAGING_PATH} {AGENT_REMOTE_PATH}; systemctl restart pupitred 2>/dev/null || true"
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AgentBinaryEntry {
    pub file: String,
    pub sha256: String,
    #[serde(default)]
    pub signature: Option<String>,
}

/// What `scripts/embed-agent.ts` writes next to the binaries the app carries.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AgentManifest {
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub notes: Vec<String>,
    pub binaries: BTreeMap<String, AgentBinaryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPayload {
    pub arch: String,
    pub version: String,
    /// `None` on a repository build: the agent then asks for the sudo password to take it.
    pub signature: Option<String>,
    pub path: String,
    pub sha256: String,
    pub content: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarriedAgent {
    pub version: String,
    pub arch: String,
    pub notes: Vec<String>,
    pub signed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentDelivery {
    pub arch: String,
    pub sha256: String,
    pub bytes: usize,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BinaryRefusal {
    #[error("this app carries no agent for {arch}")]
    Arch { arch: String },
    #[error("the carried agent {file} does not match its checksum")]
    Checksum { file: String },
    #[error("the agent could not be installed: {detail}")]
    Install { detail: String },
    #[error("the agent could not be sent: {detail}")]
    Send { detail: String },
    #[error("the agent was not placed within {} s", .after.as_secs())]
    Timeout { after: Duration },
    #[error("the server received other bytes than the ones sent")]
    Mismatch,
}

impl BinaryRefusal {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Send { .. } => "disconnected",
            Self::Timeout { .. } => "timeout",
            _ => "internal",
        }
    }
}

pub fn read_agent_manifest(dir: &Path) -> Option<AgentManifest> {
    let text = std::fs::read_to_string(dir.join(AGENT_MANIFEST)).ok()?;

    serde_json::from_str(&text).ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarriedRelease {
    pub agent: CarriedAgent,
    pub signature: Option<String>,
}

pub fn carried_release(dir: &Path, arch: &str) -> Option<CarriedRelease> {
    let manifest = read_agent_manifest(dir)?;
    let version = manifest.version.clone()?;
    let entry = manifest.binaries.get(arch)?;

    Some(CarriedRelease {
        agent: CarriedAgent {
            version,
            arch: arch.to_owned(),
            notes: manifest.notes.clone(),
            signed: entry.signature.is_some(),
        },
        signature: entry.signature.clone(),
    })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The architectures `apps/agent-rs` builds, as its `dist/pupitred-linux-<arch>` files name them.
const BUILT_ARCHITECTURES: [&str; 2] = ["amd64", "arm64"];

/// A bare `cargo build` of the agent writes its binaries and no manifest: they are placed unchecked, never offered
/// as an update, having no version.
fn built_manifest(dir: &Path) -> Option<AgentManifest> {
    let binaries: BTreeMap<String, AgentBinaryEntry> = BUILT_ARCHITECTURES
        .iter()
        .filter_map(|arch| {
            let file = format!("pupitred-linux-{arch}");
            let content = std::fs::read(dir.join(&file)).ok()?;

            Some((
                (*arch).to_owned(),
                AgentBinaryEntry {
                    file,
                    sha256: sha256_hex(&content),
                    signature: None,
                },
            ))
        })
        .collect();

    (!binaries.is_empty()).then_some(AgentManifest {
        version: None,
        notes: Vec::new(),
        binaries,
    })
}

pub fn agent_payload(dir: &Path, arch: &str) -> Result<AgentPayload, BinaryRefusal> {
    let absent = || BinaryRefusal::Arch {
        arch: arch.to_owned(),
    };
    let manifest = read_agent_manifest(dir)
        .or_else(|| built_manifest(dir))
        .ok_or_else(absent)?;
    let entry = manifest.binaries.get(arch).ok_or_else(absent)?;
    let path: PathBuf = dir.join(&entry.file);
    let content = std::fs::read(&path).map_err(|_| absent())?;
    let sha256 = sha256_hex(&content);

    if sha256 != entry.sha256 {
        return Err(BinaryRefusal::Checksum {
            file: entry.file.clone(),
        });
    }

    Ok(AgentPayload {
        arch: arch.to_owned(),
        version: manifest
            .version
            .clone()
            .unwrap_or_else(|| UNRELEASED.to_owned()),
        signature: entry.signature.clone(),
        path: path.display().to_string(),
        sha256,
        content,
    })
}

fn shell_safe(text: &str, extra: &[u8]) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || extra.contains(&byte))
}

/// Exit 2 is an agent older than `binary install`: dev still holds NOPASSWD:ALL there, so the shell install runs.
pub fn install_command_as(user: &str, version: &str, signature: Option<&str>) -> Option<String> {
    if user == "root" {
        return Some(agent_install_command());
    }

    if !shell_safe(version, b".+-") || signature.is_some_and(|signed| !shell_safe(signed, b"+/=")) {
        return None;
    }

    let install = format!("{AGENT_REMOTE_PATH} binary install");
    let placed = match signature {
        None => vec![
            r#"IFS= read -r p; cat > "$t"; s=0"#.to_owned(),
            format!(
                r#"if sudo -n true 2>/dev/null; then sudo -n {install} --privileged < "$t" || s=$?; else {{ printf '%s\n' "$p"; cat "$t"; }} | sudo -S -p '' {install} --privileged || s=$?; fi"#
            ),
        ],
        Some(_) => vec![
            r#"cat > "$t"; s=0"#.to_owned(),
            format!(r#"sudo -n {install} < "$t" || s=$?"#),
        ],
    };

    let mut steps = vec![r#"set -e; t=$(mktemp); trap 'rm -f "$t"' EXIT"#.to_owned()];
    steps.extend(placed);
    steps.push(r#"[ "$s" -eq 2 ] || exit "$s""#.to_owned());
    steps.push(format!(
        r#"tail -n +2 "$t" | sudo -n sh -c '{}'"#,
        agent_install_command()
    ));

    Some(steps.join("; "))
}

/// An unsigned binary goes by `--privileged`, which only the sudo password on the first line opens.
pub fn pushed_input(user: &str, payload: &AgentPayload, password: Option<&str>) -> Vec<u8> {
    if user == "root" {
        return payload.content.clone();
    }

    let header = match &payload.signature {
        None => json!({ "version": payload.version }),
        Some(signature) => json!({ "signature": signature, "version": payload.version }),
    };
    let unlock = match payload.signature {
        None => format!("{}\n", password.unwrap_or_default()),
        Some(_) => String::new(),
    };
    let mut input = format!("{unlock}{header}\n").into_bytes();

    input.extend_from_slice(&payload.content);

    input
}

pub fn agent_ssh_args(args: &[String], command: &str) -> Vec<String> {
    let mut all = vec!["-o".to_owned(), "BatchMode=yes".to_owned()];

    all.extend(args.iter().cloned());
    all.push(command.to_owned());

    all
}

fn received_sum(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let found = line.split_whitespace().next()?;
        let is_sum = found.len() == 64
            && found
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));

        is_sum.then(|| found.to_owned())
    })
}

pub struct SendAgent<'a> {
    pub ssh: &'a Path,
    pub args: &'a [String],
    pub payload: &'a AgentPayload,
    pub user: &'a str,
    /// Rides the first line of stdin, never the command line.
    pub password: Option<&'a str>,
    pub timeout: Duration,
}

pub fn send_agent_binary(send: &SendAgent<'_>) -> Result<AgentDelivery, BinaryRefusal> {
    let payload = send.payload;
    let command = install_command_as(send.user, &payload.version, payload.signature.as_deref())
        .ok_or_else(|| BinaryRefusal::Install {
            detail: payload.version.clone(),
        })?;

    let run = run_ssh(SshCommand {
        program: send.ssh,
        args: agent_ssh_args(send.args, &command),
        stdin: pushed_input(send.user, payload, send.password),
        env: Vec::new(),
        timeout: send.timeout,
        scope: "binary",
    });

    let (code, stdout, stderr) = match run {
        SshRun::Failed { message } => return Err(BinaryRefusal::Send { detail: message }),
        SshRun::Timeout { .. } => {
            return Err(BinaryRefusal::Timeout {
                after: send.timeout,
            });
        }
        SshRun::Exited {
            code,
            stdout,
            stderr,
        } => (code, stdout, stderr),
    };

    let received = received_sum(&stdout);
    let Some(received) = received.filter(|_| code == Some(0)) else {
        let line = last_line(&stderr);

        return Err(BinaryRefusal::Install {
            detail: if line.is_empty() {
                code.map_or_else(|| "null".to_owned(), |code| code.to_string())
            } else {
                line
            },
        });
    };

    if received != payload.sha256 {
        return Err(BinaryRefusal::Mismatch);
    }

    Ok(AgentDelivery {
        arch: payload.arch.clone(),
        sha256: received,
        bytes: payload.content.len(),
        path: AGENT_REMOTE_PATH.to_owned(),
    })
}
