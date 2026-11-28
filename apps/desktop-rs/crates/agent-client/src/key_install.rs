use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use data::ssh_config::{Origin, SshPaths, SshServer, ssh_args};
use regex::Regex;

use crate::ssh_run::{SshCommand, SshRun, last_line, run_ssh};

pub const CONNECT_TIMEOUT_S: u32 = 10;

pub const RUN_TIMEOUT: Duration = Duration::from_secs(30);

const HELPER_MODE: u32 = 0o700;

fn pattern(text: &str) -> Option<Regex> {
    Regex::new(text).ok()
}

/// Strict on purpose: the line is quoted into a shell script, so no quote or newline may pass.
static PUBLIC_KEY: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"^(ssh-(ed25519|rsa|dss)|ecdsa-sha2-nistp(256|384|521)|sk-(ssh-ed25519|ecdsa-sha2-nistp256)@openssh\.com) [A-Za-z0-9+/=]{32,}( [^\r\n']*)?$",
    )
});
static METHODS: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"Permission denied \(([^)]*)\)"));
static OFFERS_PASSWORD: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)password|keyboard-interactive"));
static HOST_KEY_REFUSAL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"(?i)Host key verification failed|REMOTE HOST IDENTIFICATION HAS CHANGED")
});
static UNREACHABLE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"(?i)Connection (refused|timed out|closed)|No route to host|could not resolve|Operation timed out|Network is unreachable",
    )
});
static DENIED: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)Permission denied|Authentication failed"));

fn matches(regex: &LazyLock<Option<Regex>>, text: &str) -> bool {
    regex.as_ref().is_some_and(|regex| regex.is_match(text))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rebuff {
    Password,
    NoPassword,
    HostKey,
    Unreachable,
    Other,
}

pub fn rebuff_of(stderr: &str) -> Rebuff {
    if matches(&HOST_KEY_REFUSAL, stderr) {
        return Rebuff::HostKey;
    }

    if matches(&UNREACHABLE, stderr) {
        return Rebuff::Unreachable;
    }

    let methods = METHODS
        .as_ref()
        .and_then(|regex| regex.captures(stderr))
        .and_then(|captures| captures.get(1).map(|found| found.as_str().to_owned()));

    if let Some(methods) = methods {
        return if matches(&OFFERS_PASSWORD, &methods) {
            Rebuff::Password
        } else {
            Rebuff::NoPassword
        };
    }

    if matches(&DENIED, stderr) {
        Rebuff::Password
    } else {
        Rebuff::Other
    }
}

/// The newline guard keeps the key off the end of a last line lacking one, which would break both keys.
pub fn authorize_script(public_key: &str) -> Option<String> {
    let line = public_key.trim();

    if !matches(&PUBLIC_KEY, line) {
        return None;
    }

    Some(format!(
        r#"set -e
umask 077
mkdir -p "$HOME/.ssh"
chmod 700 "$HOME/.ssh"
touch "$HOME/.ssh/authorized_keys"
chmod 600 "$HOME/.ssh/authorized_keys"
if ! grep -qxF '{line}' "$HOME/.ssh/authorized_keys"; then
  if [ -s "$HOME/.ssh/authorized_keys" ] && [ -n "$(tail -c 1 "$HOME/.ssh/authorized_keys")" ]; then
    printf '\n' >> "$HOME/.ssh/authorized_keys"
  fi
  printf '%s\n' '{line}' >> "$HOME/.ssh/authorized_keys"
fi
"#
    ))
}

/// A master opened by the password would let the verification pass without the key.
pub const ALONE: [&str; 4] = ["-o", "ControlPath=none", "-o", "ControlMaster=no"];

fn with_alone(rest: impl IntoIterator<Item = String>) -> Vec<String> {
    ALONE
        .iter()
        .map(|part| (*part).to_owned())
        .chain(rest)
        .collect()
}

pub fn opens_args(server: &SshServer, paths: &SshPaths) -> Vec<String> {
    with_alone(
        [
            "-o".to_owned(),
            "BatchMode=yes".to_owned(),
            "-o".to_owned(),
            format!("ConnectTimeout={CONNECT_TIMEOUT_S}"),
        ]
        .into_iter()
        .chain(ssh_args(server, paths))
        .chain(["true".to_owned()]),
    )
}

/// `ssh` skips the default ~/.ssh/id_* keys whenever an `IdentityFile` is set, as the app's config always does.
const DEFAULT_IDENTITIES: [&str; 5] = [
    "id_ed25519",
    "id_ecdsa",
    "id_ecdsa_sk",
    "id_ed25519_sk",
    "id_rsa",
];

pub fn own_identities(home: &Path) -> Vec<PathBuf> {
    DEFAULT_IDENTITIES
        .iter()
        .map(|name| home.join(".ssh").join(name))
        .filter(|path| path.exists())
        .collect()
}

fn identity_args(identities: &[PathBuf]) -> Vec<String> {
    identities
        .iter()
        .flat_map(|path| ["-i".to_owned(), path.display().to_string()])
        .collect()
}

pub fn offered_args(server: &SshServer, paths: &SshPaths, identities: &[PathBuf]) -> Vec<String> {
    with_alone(
        [
            "-o".to_owned(),
            "BatchMode=yes".to_owned(),
            "-o".to_owned(),
            "IdentitiesOnly=no".to_owned(),
            "-o".to_owned(),
            format!("ConnectTimeout={CONNECT_TIMEOUT_S}"),
        ]
        .into_iter()
        .chain(identity_args(identities))
        .chain(ssh_args(server, paths))
        .chain(["sh -s".to_owned()]),
    )
}

/// With keys still offered, a refused password would read as a denied key and the screen would ask wrong.
pub fn password_args(server: &SshServer, paths: &SshPaths) -> Vec<String> {
    with_alone(
        [
            "-o",
            "BatchMode=no",
            "-o",
            "PubkeyAuthentication=no",
            "-o",
            "PreferredAuthentications=password,keyboard-interactive",
            "-o",
            "NumberOfPasswordPrompts=1",
            "-o",
        ]
        .into_iter()
        .map(str::to_owned)
        .chain([format!("ConnectTimeout={CONNECT_TIMEOUT_S}")])
        .chain(ssh_args(server, paths))
        .chain(["sh -s".to_owned()]),
    )
}

#[cfg(unix)]
fn owner_only(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::set_permissions(path, std::fs::Permissions::from_mode(HELPER_MODE))
}

#[cfg(not(unix))]
fn owner_only(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Holds no secret: it prints a variable of the environment of that one `ssh`.
pub fn write_askpass(dir: &Path) -> std::io::Result<PathBuf> {
    let file = dir.join("askpass");

    std::fs::create_dir_all(dir)?;
    owner_only(dir)?;
    std::fs::write(&file, "#!/bin/sh\nprintf '%s\\n' \"$PUPITRE_ASKPASS\"\n")?;
    owner_only(&file)?;

    Ok(file)
}

/// Windows OpenSSH has no `SSH_ASKPASS`: it prompts on a console the app does not have.
pub fn installs_with_password() -> bool {
    !cfg!(windows)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub code: Option<i32>,
    pub stderr: String,
}

/// Our own timeout is worded like the network's so `rebuff_of` reads it as unreachable.
pub fn ask_ssh(
    ssh: &Path,
    args: Vec<String>,
    stdin: &str,
    env: Vec<(String, String)>,
    timeout: Duration,
) -> Ran {
    let run = run_ssh(SshCommand {
        program: ssh,
        args,
        stdin: stdin.as_bytes().to_vec(),
        env,
        timeout,
        scope: "key",
    });

    match run {
        SshRun::Exited { code, stderr, .. } => Ran { code, stderr },
        SshRun::Timeout { .. } => Ran {
            code: None,
            stderr: "Operation timed out".to_owned(),
        },
        SshRun::Failed { message } => Ran {
            code: None,
            stderr: message,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyInstallPhase {
    Reaching,
    Authorizing,
    Verifying,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyInstall {
    Opened {
        installed: bool,
    },
    /// The machine takes a password: `retry` when the one given was refused.
    Password {
        retry: bool,
    },
    /// The app cannot place the key itself; `detail` is ssh's own last line.
    Manual {
        rebuff: Rebuff,
        detail: String,
    },
    /// Windows OpenSSH cannot be handed a password.
    ManualWindows,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyInstallError {
    #[error("a system host's keys are not the app's to place")]
    SystemHost,
    #[error("the public key cannot be read")]
    Unreadable,
    #[error("the password helper could not be written: {0}")]
    Askpass(String),
}

pub struct KeyInstallOptions<'a> {
    pub ssh: &'a Path,
    pub server: &'a SshServer,
    pub paths: &'a SshPaths,
    pub public_key: &'a str,
    pub password: Option<&'a str>,
    /// A key made a moment ago cannot open the machine yet, so the first probe is skipped.
    pub fresh_key: bool,
    pub identities: &'a [PathBuf],
    pub on_phase: &'a mut dyn FnMut(KeyInstallPhase),
    pub timeout: Duration,
}

/// The password reaches ssh through `SSH_ASKPASS`: never an argument, never a file.
fn askpass_env(paths: &SshPaths, password: &str) -> Result<Vec<(String, String)>, KeyInstallError> {
    let helper =
        write_askpass(&paths.dir).map_err(|error| KeyInstallError::Askpass(error.to_string()))?;

    Ok(vec![
        (
            "DISPLAY".to_owned(),
            std::env::var("DISPLAY").unwrap_or_else(|_| ":0".to_owned()),
        ),
        ("PUPITRE_ASKPASS".to_owned(), password.to_owned()),
        ("SSH_ASKPASS".to_owned(), helper.display().to_string()),
        ("SSH_ASKPASS_REQUIRE".to_owned(), "force".to_owned()),
    ])
}

pub fn install_key(options: KeyInstallOptions<'_>) -> Result<KeyInstall, KeyInstallError> {
    if options.server.origin != Origin::App {
        return Err(KeyInstallError::SystemHost);
    }

    let script = authorize_script(options.public_key).ok_or(KeyInstallError::Unreadable)?;

    if options.password.is_some() && !installs_with_password() {
        return Ok(KeyInstall::ManualWindows);
    }

    let opens = || {
        ask_ssh(
            options.ssh,
            opens_args(options.server, options.paths),
            "",
            Vec::new(),
            options.timeout,
        )
    };

    if !options.fresh_key {
        (options.on_phase)(KeyInstallPhase::Reaching);

        if opens().code == Some(0) {
            return Ok(KeyInstall::Opened { installed: false });
        }
    }

    (options.on_phase)(KeyInstallPhase::Authorizing);

    let pushed = match options.password {
        Some(password) => ask_ssh(
            options.ssh,
            password_args(options.server, options.paths),
            &script,
            askpass_env(options.paths, password)?,
            options.timeout,
        ),
        None => ask_ssh(
            options.ssh,
            offered_args(options.server, options.paths, options.identities),
            &script,
            Vec::new(),
            options.timeout,
        ),
    };

    if pushed.code != Some(0) {
        let rebuff = rebuff_of(&pushed.stderr);

        if rebuff == Rebuff::Password && installs_with_password() {
            return Ok(KeyInstall::Password {
                retry: options.password.is_some(),
            });
        }

        return Ok(KeyInstall::Manual {
            rebuff,
            detail: last_line(&pushed.stderr),
        });
    }

    (options.on_phase)(KeyInstallPhase::Verifying);

    let opened = opens();

    if opened.code == Some(0) {
        Ok(KeyInstall::Opened { installed: true })
    } else {
        Ok(KeyInstall::Manual {
            rebuff: Rebuff::Other,
            detail: last_line(&opened.stderr),
        })
    }
}
