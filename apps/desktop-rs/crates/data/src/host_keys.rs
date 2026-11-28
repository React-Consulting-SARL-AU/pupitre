use std::ffi::OsStr;
use std::io::{self, Write};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::files::{FileModes, JsonObject, read_optional, write_atomically};
use crate::servers::{ServersError, ServersStore};
use crate::ssh_config::{Origin, SshPaths, known_hosts_key};

const FILE_MODE: u32 = 0o600;
const SCAN_TIMEOUT_S: &str = "3";
const FINGERPRINT_PREFIX: &str = "SHA256:";

/// The two answers a changed key offers: the machine was reinstalled, or stop.
pub const REINSTALLED_ACTION: &str = "reinstalled";
pub const CHANGED_ACTIONS: [&str; 2] = [REINSTALLED_ACTION, "cancel"];
pub const CHANGED_PHRASE: &str = "refusal.hostKey.changed";

#[derive(Debug, Clone, PartialEq)]
pub enum HostKeyDecision {
    FirstContact,
    Trusted {
        fingerprint: String,
    },
    Changed {
        expected: String,
        observed: Option<String>,
    },
}

/// The system's `ssh-keyscan` and `ssh-keygen`; tests replace the scan, which would reach the network.
pub trait SshTools {
    fn keyscan(&self, host: &str, port: u32) -> Option<String>;
    fn keygen(&self, args: &[&OsStr], input: Option<&str>) -> Option<String>;
}

pub struct SystemSsh;

fn output(mut command: Command, input: Option<&str>) -> Option<String> {
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    if let Some(input) = input {
        child.stdin.take()?.write_all(input.as_bytes()).ok()?;
    }

    let done = child.wait_with_output().ok()?;

    done.status
        .success()
        .then(|| String::from_utf8_lossy(&done.stdout).into_owned())
}

impl SshTools for SystemSsh {
    fn keyscan(&self, host: &str, port: u32) -> Option<String> {
        let mut command = Command::new("ssh-keyscan");
        command.args(["-p", &port.to_string(), "-T", SCAN_TIMEOUT_S, host]);

        output(command, None)
    }

    fn keygen(&self, args: &[&OsStr], input: Option<&str>) -> Option<String> {
        let mut command = Command::new("ssh-keygen");
        command.args(args);

        output(command, input)
    }
}

fn fingerprints(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;

    while let Some(at) = rest.find(FINGERPRINT_PREFIX) {
        let tail = &rest[at + FINGERPRINT_PREFIX.len()..];
        let length = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')))
            .unwrap_or(tail.len());

        if length > 0 {
            found.push(format!("{FINGERPRINT_PREFIX}{}", &tail[..length]));
        }

        rest = &tail[length..];
    }

    found
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveKey {
    pub fingerprint: String,
    pub line: String,
}

/// `ssh-keygen` prints fingerprints in the order of the lines it was given, which pairs each with its line.
pub fn live_keys(tools: &dyn SshTools, host: &str, port: u32) -> Vec<LiveKey> {
    let Some(scanned) = tools.keyscan(host, port) else {
        return Vec::new();
    };

    let lines = key_lines(&scanned);

    if lines.is_empty() {
        return Vec::new();
    }

    let listed = tools
        .keygen(
            &[OsStr::new("-lf"), OsStr::new("-")],
            Some(&lines.join("\n")),
        )
        .map(|text| fingerprints(&text))
        .unwrap_or_default();

    if listed.len() != lines.len() {
        return Vec::new();
    }

    listed
        .into_iter()
        .zip(lines)
        .map(|(fingerprint, line)| LiveKey { fingerprint, line })
        .collect()
}

fn listing(tools: &dyn SshTools, host: &str, port: u32, paths: &SshPaths) -> Option<String> {
    if !paths.known_hosts_path.exists() {
        return None;
    }

    let key = known_hosts_key(host, port);

    tools.keygen(
        &[
            OsStr::new("-l"),
            OsStr::new("-F"),
            OsStr::new(&key),
            OsStr::new("-f"),
            paths.known_hosts_path.as_os_str(),
        ],
        None,
    )
}

/// The system known_hosts is never consulted: the app trusts only what it recorded itself.
pub fn observed_fingerprint(
    tools: &dyn SshTools,
    host: &str,
    port: u32,
    paths: &SshPaths,
) -> Option<String> {
    fingerprints(&listing(tools, host, port, paths)?)
        .into_iter()
        .next()
}

/// Ed25519 is the one key the agent declares when it trades its token; other types are left to the platform.
pub fn ed25519_fingerprint(
    tools: &dyn SshTools,
    host: &str,
    port: u32,
    paths: &SshPaths,
) -> Option<String> {
    ed25519_of(&listing(tools, host, port, paths)?)
}

/// A line of `ssh-keygen -l` naming an Ed25519 key: `<host> ED25519 SHA256:…`.
fn lists_ed25519(line: &str) -> bool {
    line.match_indices("ED25519").any(|(at, word)| {
        let after = &line[at + word.len()..];

        line[..at].ends_with(char::is_whitespace)
            && after.starts_with(char::is_whitespace)
            && after.trim_start().starts_with(FINGERPRINT_PREFIX)
    })
}

pub fn ed25519_of(listing: &str) -> Option<String> {
    listing
        .split('\n')
        .find(|line| !line.starts_with('#') && lists_ed25519(line))
        .and_then(|line| fingerprints(line).into_iter().next())
}

pub fn forget_host_key(tools: &dyn SshTools, host: &str, port: u32, paths: &SshPaths) {
    if !paths.known_hosts_path.exists() {
        return;
    }

    let key = known_hosts_key(host, port);

    // Nothing recorded for that host is not a failure.
    let _ = tools.keygen(
        &[
            OsStr::new("-R"),
            OsStr::new(&key),
            OsStr::new("-f"),
            paths.known_hosts_path.as_os_str(),
        ],
        None,
    );
}

fn with_fingerprint(
    store: &mut ServersStore,
    id: &str,
    pin: Option<&str>,
) -> Result<(), ServersError> {
    store.write(|current| {
        let mut document = current.to_document();

        if let Some(Value::Array(servers)) = document.get_mut("servers") {
            for server in servers.iter_mut().filter_map(Value::as_object_mut) {
                if server.get("id").and_then(Value::as_str) == Some(id) {
                    pin_on(server, pin);
                }
            }
        }

        document
    })?;

    Ok(())
}

fn pin_on(server: &mut JsonObject, pin: Option<&str>) {
    match pin {
        Some(pin) => {
            server.insert("hostFingerprint".to_owned(), Value::from(pin));
        }
        None => {
            server.shift_remove("hostFingerprint");
        }
    }
}

/// A first contact is pinned now: the fingerprint `ssh` just accepted is the one compared against from here on.
pub fn host_key(
    store: &mut ServersStore,
    tools: &dyn SshTools,
    paths: &SshPaths,
    id: &str,
) -> Result<HostKeyDecision, ServersError> {
    let Some(server) = store
        .by_id(id)
        .filter(|server| server.origin == Origin::App)
        .cloned()
    else {
        return Ok(HostKeyDecision::FirstContact);
    };

    let held = observed_fingerprint(tools, &server.host, server.port, paths);
    let live = live_keys(tools, &server.host, server.port);
    let presented = live
        .iter()
        .find(|key| Some(&key.fingerprint) == server.host_fingerprint.as_ref());

    if held.is_none()
        && let Some(presented) = presented
    {
        record_host_key(&presented.line, paths)?;
    }

    let observed = held.or_else(|| presented.map(|key| key.fingerprint.clone()));
    let fingerprints: Vec<String> = live.iter().map(|key| key.fingerprint.clone()).collect();
    let decision = host_key_decision(
        server.host_fingerprint.as_deref(),
        observed.as_deref(),
        &fingerprints,
    );

    if decision == HostKeyDecision::FirstContact
        && let Some(observed) = observed.as_deref()
    {
        with_fingerprint(store, id, Some(observed))?;
    }

    Ok(decision)
}

/// The reader said the machine was reinstalled: its recorded key and its pin go, the next contact pins anew.
pub fn trust_reinstalled(
    store: &mut ServersStore,
    tools: &dyn SshTools,
    paths: &SshPaths,
    id: &str,
) -> Result<(), ServersError> {
    let Some(server) = store.by_id(id).cloned() else {
        return Ok(());
    };

    if server.origin == Origin::App {
        forget_host_key(tools, &server.host, server.port, paths);
    }

    with_fingerprint(store, id, None)
}

/// A pin left by a removed server at an address no other app server uses goes, so the next server there starts clean.
pub fn forget_orphan_pin(
    store: &ServersStore,
    tools: &dyn SshTools,
    paths: &SshPaths,
    host: &str,
    port: u32,
) -> bool {
    let shared =
        store.read().servers.iter().any(|server| {
            server.origin == Origin::App && server.host == host && server.port == port
        });

    if shared {
        return false;
    }

    forget_host_key(tools, host, port, paths);

    true
}

/// `live` wins over the file: a server rebuilt at the same address leaves file and pin agreeing and both wrong.
pub fn host_key_decision(
    pinned: Option<&str>,
    observed: Option<&str>,
    live: &[String],
) -> HostKeyDecision {
    let Some(pinned) = pinned.filter(|pin| !pin.is_empty()) else {
        return HostKeyDecision::FirstContact;
    };

    if let Some(first) = live.first()
        && !live.iter().any(|key| key == pinned)
    {
        return HostKeyDecision::Changed {
            expected: pinned.to_owned(),
            observed: Some(first.clone()),
        };
    }

    if observed == Some(pinned) {
        return HostKeyDecision::Trusted {
            fingerprint: pinned.to_owned(),
        };
    }

    HostKeyDecision::Changed {
        expected: pinned.to_owned(),
        observed: observed.map(str::to_owned),
    }
}

pub fn key_lines(scanned: &str) -> Vec<String> {
    scanned
        .split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// A granted server comes with only a fingerprint; strict `ssh` would refuse a host its known_hosts never met.
pub fn record_host_key(line: &str, paths: &SshPaths) -> io::Result<()> {
    let held = read_optional(&paths.known_hosts_path)?.unwrap_or_default();
    let lead = if held.is_empty() || held.ends_with('\n') {
        ""
    } else {
        "\n"
    };

    write_atomically(
        &paths.known_hosts_path,
        format!("{held}{lead}{line}\n"),
        FileModes {
            file: Some(FILE_MODE),
            dir: None,
        },
    )
}
