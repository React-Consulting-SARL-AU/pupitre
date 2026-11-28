use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use agent_client::reach::{AddressReach, ReachFailure};
use agent_client::ssh_run::{SshCommand, SshRun, last_line, run_ssh};
use data::servers::Server;
use data::ssh_config::{Origin, SshPaths, argument, is_ssh_host, is_ssh_user, ssh_args};

use super::phrase::{Phrase, Rebuff};

pub const CONNECT_TIMEOUT_S: u32 = 10;
pub const RUN_TIMEOUT: Duration = Duration::from_secs(30);

const KEY_TYPES: [&str; 8] = [
    "ssh-ed25519",
    "ssh-rsa",
    "ssh-dss",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
];

/// `ssh` skips the default ~/.ssh/id_* keys whenever an `IdentityFile` is set, as the app's config always does.
const DEFAULT_IDENTITIES: [&str; 5] = [
    "id_ed25519",
    "id_ecdsa",
    "id_ecdsa_sk",
    "id_ed25519_sk",
    "id_rsa",
];

/// A master opened by the password would let the verification pass without the key.
const ALONE: [&str; 4] = ["-o", "ControlPath=none", "-o", "ControlMaster=no"];

/// What one `ssh` run left: its exit code (none when it never ran to an end) and what it complained about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    pub code: Option<i32>,
    pub stderr: String,
}

/// The system's `ssh`, or a recorded one in the tests.
pub trait Runner: Send + Sync {
    fn run(&self, args: Vec<String>, stdin: &str, env: Vec<(String, String)>) -> Ran;
}

pub struct SystemSsh {
    pub program: PathBuf,
    pub timeout: Duration,
}

impl Runner for SystemSsh {
    /// Our own timeout is worded like the network's so `rebuff_of` reads it as unreachable.
    fn run(&self, args: Vec<String>, stdin: &str, env: Vec<(String, String)>) -> Ran {
        let ran = run_ssh(SshCommand {
            program: &self.program,
            args,
            stdin: stdin.as_bytes().to_vec(),
            env,
            timeout: self.timeout,
            scope: "key",
        });

        match ran {
            SshRun::Exited { code, stderr, .. } => Ran { code, stderr },
            SshRun::Timeout { .. } => Ran {
                code: None,
                stderr: "Operation timed out".into(),
            },
            SshRun::Failed { message } => Ran {
                code: None,
                stderr: message,
            },
        }
    }
}

/// The demo's new machines, which no `ssh` ever leaves for: a password lays the key, the key opens them after.
#[derive(Default)]
pub struct DemoSsh {
    keyed: AtomicBool,
}

impl Runner for DemoSsh {
    fn run(&self, _: Vec<String>, _: &str, env: Vec<(String, String)>) -> Ran {
        if !env.is_empty() {
            self.keyed.store(true, Ordering::SeqCst);
        }

        if self.keyed.load(Ordering::SeqCst) {
            Ran {
                code: Some(0),
                stderr: String::new(),
            }
        } else {
            Ran {
                code: Some(255),
                stderr: "Permission denied (publickey,password).".into(),
            }
        }
    }
}

/// The demo's answer at any address, as an OpenSSH banner reads.
pub fn demo_reach(_: &str, _: u32) -> AddressReach {
    AddressReach::Reached {
        ms: 38,
        software: "OpenSSH_9.6p1".into(),
    }
}

fn holds(text: &str, needles: &[&str]) -> bool {
    let lowered = text.to_lowercase();

    needles.iter().any(|needle| lowered.contains(needle))
}

pub fn rebuff_of(stderr: &str) -> Rebuff {
    if holds(
        stderr,
        &[
            "host key verification failed",
            "remote host identification has changed",
        ],
    ) {
        return Rebuff::HostKey;
    }

    if holds(
        stderr,
        &[
            "connection refused",
            "connection timed out",
            "connection closed",
            "no route to host",
            "could not resolve",
            "operation timed out",
            "network is unreachable",
        ],
    ) {
        return Rebuff::Unreachable;
    }

    let methods = stderr
        .split_once("Permission denied (")
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(methods, _)| methods);

    if let Some(methods) = methods {
        return if holds(methods, &["password", "keyboard-interactive"]) {
            Rebuff::Password
        } else {
            Rebuff::NoPassword
        };
    }

    if holds(stderr, &["permission denied", "authentication failed"]) {
        Rebuff::Password
    } else {
        Rebuff::Other
    }
}

/// Strict on purpose: the line is quoted into a shell script, so no quote or newline may pass.
fn is_public_key(line: &str) -> bool {
    if line.contains(['\r', '\n', '\'']) {
        return false;
    }

    let mut parts = line.splitn(3, ' ');
    let kind = parts.next().unwrap_or_default();
    let blob = parts.next().unwrap_or_default();

    KEY_TYPES.contains(&kind)
        && blob.len() >= 32
        && blob
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
}

/// The newline guard keeps the key off the end of a last line lacking one, which would break both keys.
pub fn authorize_script(public_key: &str) -> Option<String> {
    let line = public_key.trim();

    if !is_public_key(line) {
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

fn options(pairs: &[&str]) -> Vec<String> {
    pairs.iter().map(|part| (*part).to_owned()).collect()
}

fn timeout_option() -> [String; 2] {
    ["-o".into(), format!("ConnectTimeout={CONNECT_TIMEOUT_S}")]
}

pub fn opens_args(server: &Server, paths: &SshPaths) -> Vec<String> {
    [
        options(&ALONE),
        options(&["-o", "BatchMode=yes"]),
        timeout_option().to_vec(),
        ssh_args(&server.ssh(), paths),
        vec!["true".into()],
    ]
    .concat()
}

fn identity_args(identities: &[PathBuf]) -> Vec<String> {
    identities
        .iter()
        .flat_map(|path| ["-i".to_owned(), path.display().to_string()])
        .collect()
}

pub fn offered_args(server: &Server, paths: &SshPaths, identities: &[PathBuf]) -> Vec<String> {
    [
        options(&ALONE),
        options(&["-o", "BatchMode=yes", "-o", "IdentitiesOnly=no"]),
        timeout_option().to_vec(),
        identity_args(identities),
        ssh_args(&server.ssh(), paths),
        vec!["sh -s".into()],
    ]
    .concat()
}

/// With keys still offered, a refused password would read as a denied key and the screen would ask wrong.
pub fn password_args(server: &Server, paths: &SshPaths) -> Vec<String> {
    [
        options(&ALONE),
        options(&[
            "-o",
            "BatchMode=no",
            "-o",
            "PubkeyAuthentication=no",
            "-o",
            "PreferredAuthentications=password,keyboard-interactive",
            "-o",
            "NumberOfPasswordPrompts=1",
        ]),
        timeout_option().to_vec(),
        ssh_args(&server.ssh(), paths),
        vec!["sh -s".into()],
    ]
    .concat()
}

pub fn own_identities(home: &Path) -> Vec<PathBuf> {
    DEFAULT_IDENTITIES
        .iter()
        .map(|name| home.join(".ssh").join(name))
        .filter(|path| path.exists())
        .collect()
}

/// Holds no secret: it prints a variable of the environment of that one `ssh`.
pub fn write_askpass(dir: &Path) -> std::io::Result<PathBuf> {
    let file = dir.join("askpass");

    std::fs::create_dir_all(dir)?;
    std::fs::write(&file, "#!/bin/sh\nprintf '%s\\n' \"$PUPITRE_ASKPASS\"\n")?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700))?;
    }

    Ok(file)
}

/// Windows OpenSSH has no `SSH_ASKPASS`: it prompts on a console the app does not have.
pub fn installs_with_password() -> bool {
    !cfg!(windows)
}

fn askpass_env(paths: &SshPaths, password: &str) -> std::io::Result<Vec<(String, String)>> {
    let helper = write_askpass(&paths.dir)?;

    Ok(vec![
        (
            "DISPLAY".into(),
            std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into()),
        ),
        ("PUPITRE_ASKPASS".into(), password.into()),
        ("SSH_ASKPASS".into(), helper.display().to_string()),
        ("SSH_ASKPASS_REQUIRE".into(), "force".into()),
    ])
}

/// `Verifying` signs in with the key alone: a key written into a file nobody reads does not work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPhase {
    Reaching,
    Authorizing,
    Verifying,
}

impl KeyPhase {
    pub const ALL: [Self; 3] = [Self::Reaching, Self::Authorizing, Self::Verifying];
}

/// `retry`: a password was tried and refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyInstall {
    Opened { installed: bool },
    Password { retry: bool },
    Manual(Phrase),
}

pub struct KeyInstallRun<'a> {
    pub server: &'a Server,
    pub paths: &'a SshPaths,
    pub public_key: &'a str,
    pub password: Option<&'a str>,
    /// A key made a moment ago cannot open the machine yet, so the first probe is skipped.
    pub fresh_key: bool,
    pub identities: &'a [PathBuf],
}

fn manual(rebuff: Rebuff, stderr: &str) -> KeyInstall {
    KeyInstall::Manual(Phrase::KeyInstall {
        rebuff,
        detail: last_line(stderr),
    })
}

pub fn install_key(
    run: &KeyInstallRun<'_>,
    ssh: &dyn Runner,
    on_phase: &dyn Fn(KeyPhase),
) -> Result<KeyInstall, Phrase> {
    if run.server.origin != Origin::App {
        return Err(Phrase::KeySystem);
    }

    let script = authorize_script(run.public_key).ok_or(Phrase::KeyUnreadable)?;

    if run.password.is_some() && !installs_with_password() {
        return Ok(KeyInstall::Manual(Phrase::KeyInstallWindows));
    }

    if !run.fresh_key {
        on_phase(KeyPhase::Reaching);

        if ssh
            .run(opens_args(run.server, run.paths), "", Vec::new())
            .code
            == Some(0)
        {
            return Ok(KeyInstall::Opened { installed: false });
        }
    }

    on_phase(KeyPhase::Authorizing);

    let pushed = match run.password {
        Some(password) => {
            let env = askpass_env(run.paths, password).map_err(|_| Phrase::ServerAdded)?;

            ssh.run(password_args(run.server, run.paths), &script, env)
        }
        None => ssh.run(
            offered_args(run.server, run.paths, run.identities),
            &script,
            Vec::new(),
        ),
    };

    if pushed.code != Some(0) {
        let rebuff = rebuff_of(&pushed.stderr);

        if rebuff == Rebuff::Password && installs_with_password() {
            return Ok(KeyInstall::Password {
                retry: run.password.is_some(),
            });
        }

        return Ok(manual(rebuff, &pushed.stderr));
    }

    on_phase(KeyPhase::Verifying);

    let opened = ssh.run(opens_args(run.server, run.paths), "", Vec::new());

    Ok(if opened.code == Some(0) {
        KeyInstall::Opened { installed: true }
    } else {
        manual(Rebuff::Other, &opened.stderr)
    })
}

/// Electron's `ServerKnock`: an address and an account the form typed, before any server exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Knock {
    pub host: String,
    pub port: u32,
    pub user: String,
    /// Offered too, so a machine this key already opens is not asked for a password.
    pub key_file: Option<PathBuf>,
}

/// "Manual": the app cannot put its key there by itself, and says why before the server exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    Opens,
    Password,
    Manual(Phrase),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    Reached {
        software: String,
        ms: u64,
        access: Access,
    },
    Failed(Phrase),
}

pub fn knock_args(target: &Knock, paths: &SshPaths, identities: &[PathBuf]) -> Vec<String> {
    let offered: Vec<PathBuf> = identities
        .iter()
        .cloned()
        .chain(target.key_file.clone())
        .collect();

    [
        options(&ALONE),
        vec!["-F".into(), paths.config_path.display().to_string()],
        options(&["-o", "BatchMode=yes", "-o", "IdentitiesOnly=no"]),
        timeout_option().to_vec(),
        vec![
            "-o".into(),
            format!(
                "UserKnownHostsFile={}",
                argument(&paths.known_hosts_path.display().to_string())
            ),
            "-o".into(),
            "StrictHostKeyChecking=accept-new".into(),
            "-p".into(),
            target.port.to_string(),
            "-l".into(),
            target.user.clone(),
        ],
        identity_args(&offered),
        vec![target.host.clone(), "true".into()],
    ]
    .concat()
}

/// A mismatched host key is refused, unless no listed server owns the pin: then it is a leftover, dropped once.
pub fn probe_access(
    target: &Knock,
    paths: &SshPaths,
    ssh: &dyn Runner,
    identities: &[PathBuf],
    forget_stale_pin: &dyn Fn() -> bool,
) -> Access {
    let args = knock_args(target, paths, identities);
    let mut ran = ssh.run(args.clone(), "", Vec::new());

    if ran.code != Some(0) && rebuff_of(&ran.stderr) == Rebuff::HostKey && forget_stale_pin() {
        ran = ssh.run(args, "", Vec::new());
    }

    if ran.code == Some(0) {
        return Access::Opens;
    }

    match rebuff_of(&ran.stderr) {
        Rebuff::Password if installs_with_password() => Access::Password,
        Rebuff::Password => Access::Manual(Phrase::KeyInstallWindows),
        rebuff => Access::Manual(Phrase::KeyInstall {
            rebuff,
            detail: last_line(&ran.stderr),
        }),
    }
}

pub fn reach_phrase(failure: ReachFailure, host: &str, port: u32) -> Phrase {
    let host = host.to_owned();

    match failure {
        ReachFailure::BadPort => Phrase::PortInvalid,
        ReachFailure::Refused => Phrase::ReachRefused { host, port },
        ReachFailure::Unreachable => Phrase::ReachUnreachable { host },
        ReachFailure::Timeout => Phrase::ReachTimeout { host, port },
        ReachFailure::NotSsh => Phrase::ReachWrongPort { host, port },
    }
}

/// The address first, from its banner alone; the account only once the address has answered.
pub fn knock(
    target: &Knock,
    reach: impl FnOnce(&str, u32) -> AddressReach,
    access: impl FnOnce(&Knock) -> Access,
) -> Reach {
    if !is_ssh_host(&target.host) {
        return Reach::Failed(Phrase::SetupHost {
            host: target.host.clone(),
        });
    }

    if !is_ssh_user(&target.user) {
        return Reach::Failed(Phrase::SetupUser {
            user: target.user.clone(),
        });
    }

    match reach(&target.host, target.port) {
        AddressReach::Failed(failure) => {
            Reach::Failed(reach_phrase(failure, &target.host, target.port))
        }
        AddressReach::Reached { ms, software } => Reach::Reached {
            software,
            ms,
            access: access(target),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use data::ssh_config::app_ssh_paths;

    use super::*;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOx0K3cJbM6a3qN0yVwJ8tq9b4wq pupitre";

    /// A run as asked: its arguments, what went to its input, and its environment.
    type Asked = (Vec<String>, String, Vec<(String, String)>);

    /// Answers each run in turn and remembers what it was asked.
    struct Script {
        answers: Mutex<Vec<Ran>>,
        asked: Mutex<Vec<Asked>>,
    }

    impl Script {
        fn new(answers: &[(i32, &str)]) -> Self {
            Self {
                answers: Mutex::new(
                    answers
                        .iter()
                        .rev()
                        .map(|(code, stderr)| Ran {
                            code: Some(*code),
                            stderr: (*stderr).into(),
                        })
                        .collect(),
                ),
                asked: Mutex::new(Vec::new()),
            }
        }

        fn asked(&self) -> Vec<Asked> {
            self.asked
                .lock()
                .map(|asked| asked.clone())
                .unwrap_or_default()
        }
    }

    impl Runner for Script {
        fn run(&self, args: Vec<String>, stdin: &str, env: Vec<(String, String)>) -> Ran {
            if let Ok(mut asked) = self.asked.lock() {
                asked.push((args, stdin.into(), env));
            }

            self.answers
                .lock()
                .ok()
                .and_then(|mut answers| answers.pop())
                .unwrap_or(Ran {
                    code: Some(255),
                    stderr: "unexpected".into(),
                })
        }
    }

    fn server(origin: Origin) -> Server {
        Server {
            id: "srv-1".into(),
            name: "Atelier".into(),
            host: "203.0.113.10".into(),
            port: 22,
            user: "root".into(),
            origin,
            slug: None,
            key_path: Some("/k".into()),
            host_fingerprint: None,
            grant: None,
        }
    }

    fn paths(root: &Path) -> SshPaths {
        app_ssh_paths(root, root)
    }

    fn run<'a>(
        server: &'a Server,
        paths: &'a SshPaths,
        password: Option<&'a str>,
        fresh_key: bool,
    ) -> KeyInstallRun<'a> {
        KeyInstallRun {
            server,
            paths,
            public_key: KEY,
            password,
            fresh_key,
            identities: &[],
        }
    }

    fn no_phase(_: KeyPhase) {}

    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn the_script_only_adds_the_key_when_it_is_missing_and_locks_the_folder_first() {
        let script = authorize_script(KEY).unwrap_or_default();

        assert!(script.contains("grep -qxF 'ssh-ed25519 "));
        assert!(
            script.find("chmod 700").unwrap_or(usize::MAX) < script.find("printf '%s").unwrap_or(0)
        );
        assert!(script.contains("tail -c 1"));
    }

    #[test]
    fn the_script_refuses_anything_that_is_not_a_public_key_line() {
        assert_eq!(authorize_script("ssh-ed25519 short"), None);
        assert_eq!(authorize_script(&format!("{KEY}' ; rm -rf /")), None);
        assert_eq!(
            authorize_script("-----BEGIN OPENSSH PRIVATE KEY-----"),
            None
        );
    }

    #[test]
    fn a_refusal_tells_a_machine_that_wants_a_password_from_one_that_does_not() {
        assert_eq!(
            rebuff_of("root@h: Permission denied (publickey,password)."),
            Rebuff::Password
        );
        assert_eq!(
            rebuff_of("root@h: Permission denied (publickey)."),
            Rebuff::NoPassword
        );
        assert_eq!(rebuff_of("Host key verification failed."), Rebuff::HostKey);
        assert_eq!(
            rebuff_of("ssh: connect to host h port 22: Connection refused"),
            Rebuff::Unreachable
        );
        assert_eq!(rebuff_of("something else"), Rebuff::Other);
    }

    #[test]
    fn nothing_is_written_when_the_machine_already_opens() {
        let root = folder();
        let paths = paths(root.path());
        let server = server(Origin::App);
        let ssh = Script::new(&[(0, "")]);

        let answer = install_key(&run(&server, &paths, None, false), &ssh, &no_phase);

        assert_eq!(answer, Ok(KeyInstall::Opened { installed: false }));
        assert_eq!(ssh.asked().len(), 1);
    }

    #[test]
    fn the_key_is_placed_with_what_the_computer_holds_then_verified() {
        let root = folder();
        let paths = paths(root.path());
        let server = server(Origin::App);
        let ssh = Script::new(&[(255, "Permission denied (publickey)."), (0, ""), (0, "")]);
        let phases = Mutex::new(Vec::new());

        let answer = install_key(&run(&server, &paths, None, false), &ssh, &|phase| {
            if let Ok(mut phases) = phases.lock() {
                phases.push(phase);
            }
        });

        assert_eq!(answer, Ok(KeyInstall::Opened { installed: true }));
        assert_eq!(
            phases.into_inner().unwrap_or_default(),
            KeyPhase::ALL.to_vec()
        );
        assert!(ssh.asked()[1].1.contains("authorized_keys"));
    }

    #[test]
    fn a_fresh_key_does_not_knock_first() {
        let root = folder();
        let paths = paths(root.path());
        let server = server(Origin::App);
        let ssh = Script::new(&[(0, ""), (0, "")]);

        let answer = install_key(&run(&server, &paths, None, true), &ssh, &no_phase);

        assert_eq!(answer, Ok(KeyInstall::Opened { installed: true }));
        assert_eq!(ssh.asked()[0].0.last().map(String::as_str), Some("sh -s"));
    }

    #[cfg(unix)]
    #[test]
    fn the_password_is_asked_and_asked_again_when_refused() {
        let root = folder();
        let paths = paths(root.path());
        let server = server(Origin::App);
        let denied = "Permission denied (publickey,password).";

        let first = install_key(
            &run(&server, &paths, None, true),
            &Script::new(&[(255, denied)]),
            &no_phase,
        );
        let again = install_key(
            &run(&server, &paths, Some("hunter2"), true),
            &Script::new(&[(255, denied)]),
            &no_phase,
        );

        assert_eq!(first, Ok(KeyInstall::Password { retry: false }));
        assert_eq!(again, Ok(KeyInstall::Password { retry: true }));
    }

    #[cfg(unix)]
    #[test]
    fn the_password_never_reaches_the_command_line_nor_the_helper() {
        let root = folder();
        let paths = paths(root.path());
        let server = server(Origin::App);
        let ssh = Script::new(&[(0, ""), (0, "")]);

        let _ = install_key(
            &run(&server, &paths, Some("hunter2"), true),
            &ssh,
            &no_phase,
        );

        let (args, _, env) = ssh.asked()[0].clone();
        let helper = std::fs::read_to_string(paths.dir.join("askpass")).unwrap_or_default();

        assert!(!args.iter().any(|arg| arg.contains("hunter2")));
        assert!(env.contains(&("PUPITRE_ASKPASS".into(), "hunter2".into())));
        assert!(!helper.contains("hunter2"));
        assert!(args.contains(&"PubkeyAuthentication=no".into()));
    }

    #[test]
    fn a_server_that_only_takes_keys_hands_control_back() {
        let root = folder();
        let paths = paths(root.path());
        let server = server(Origin::App);
        let ssh = Script::new(&[(255, "root@h: Permission denied (publickey).")]);

        let answer = install_key(&run(&server, &paths, None, true), &ssh, &no_phase);

        assert_eq!(
            answer,
            Ok(KeyInstall::Manual(Phrase::KeyInstall {
                rebuff: Rebuff::NoPassword,
                detail: "root@h: Permission denied (publickey).".into(),
            }))
        );
    }

    #[test]
    fn a_placed_key_the_machine_does_not_accept_is_not_believed() {
        let root = folder();
        let paths = paths(root.path());
        let server = server(Origin::App);
        let ssh = Script::new(&[(0, ""), (255, "Permission denied (publickey).")]);

        let answer = install_key(&run(&server, &paths, None, true), &ssh, &no_phase);

        assert!(matches!(
            answer,
            Ok(KeyInstall::Manual(Phrase::KeyInstall {
                rebuff: Rebuff::Other,
                ..
            }))
        ));
    }

    #[test]
    fn a_system_host_receives_no_key() {
        let root = folder();
        let paths = paths(root.path());
        let server = server(Origin::System);
        let ssh = Script::new(&[]);

        let answer = install_key(&run(&server, &paths, None, false), &ssh, &no_phase);

        assert_eq!(answer, Err(Phrase::KeySystem));
        assert!(ssh.asked().is_empty());
    }

    #[test]
    fn no_attempt_reuses_a_session_and_only_the_app_key_opens_without_asking() {
        let root = folder();
        let paths = paths(root.path());
        let server = server(Origin::App);

        let opens = opens_args(&server, &paths);
        let offered = offered_args(&server, &paths, &[PathBuf::from("/home/me/.ssh/id_rsa")]);

        assert_eq!(&opens[..4], &ALONE.map(String::from));
        assert!(opens.contains(&"BatchMode=yes".into()));
        assert!(offered.contains(&"IdentitiesOnly=no".into()));
        assert!(offered.contains(&"/home/me/.ssh/id_rsa".into()));
        assert!(
            !offered
                .iter()
                .any(|arg| arg.contains("PreferredAuthentications"))
        );
    }

    fn target(key_file: Option<&str>) -> Knock {
        Knock {
            host: "203.0.113.10".into(),
            port: 2222,
            user: "root".into(),
            key_file: key_file.map(PathBuf::from),
        }
    }

    #[test]
    fn a_knock_offers_what_the_computer_holds_and_pins_in_the_app_known_hosts() {
        let root = folder();
        let paths = paths(root.path());

        let args = knock_args(
            &target(Some("/tmp/id_import")),
            &paths,
            &[PathBuf::from("/home/me/.ssh/id_ed25519")],
        );

        assert!(args.contains(&"StrictHostKeyChecking=accept-new".into()));
        assert!(
            args.iter()
                .any(|arg| arg.starts_with("UserKnownHostsFile="))
        );
        assert!(args.contains(&"/tmp/id_import".into()));
        assert!(args.contains(&"/home/me/.ssh/id_ed25519".into()));
        assert_eq!(args.last().map(String::as_str), Some("true"));
    }

    #[cfg(unix)]
    #[test]
    fn a_knock_says_whether_the_account_opens_asks_a_password_or_needs_a_hand() {
        let root = folder();
        let paths = paths(root.path());
        let never = || false;

        let opens = probe_access(&target(None), &paths, &Script::new(&[(0, "")]), &[], &never);
        let password = probe_access(
            &target(None),
            &paths,
            &Script::new(&[(255, "Permission denied (publickey,password).")]),
            &[],
            &never,
        );
        let manual = probe_access(
            &target(None),
            &paths,
            &Script::new(&[(255, "Permission denied (publickey).")]),
            &[],
            &never,
        );

        assert_eq!(opens, Access::Opens);
        assert_eq!(password, Access::Password);
        assert!(matches!(manual, Access::Manual(_)));
    }

    #[test]
    fn a_stale_pin_is_dropped_once_and_the_knock_tried_again() {
        let root = folder();
        let paths = paths(root.path());
        let ssh = Script::new(&[(255, "Host key verification failed."), (0, "")]);

        let access = probe_access(&target(None), &paths, &ssh, &[], &|| true);

        assert_eq!(access, Access::Opens);
        assert_eq!(ssh.asked().len(), 2);
    }

    #[test]
    fn a_pin_a_listed_server_holds_keeps_its_refusal() {
        let root = folder();
        let paths = paths(root.path());
        let ssh = Script::new(&[(255, "Host key verification failed.")]);

        let access = probe_access(&target(None), &paths, &ssh, &[], &|| false);

        assert!(matches!(
            access,
            Access::Manual(Phrase::KeyInstall {
                rebuff: Rebuff::HostKey,
                ..
            })
        ));
        assert_eq!(ssh.asked().len(), 1);
    }

    #[test]
    fn a_knock_refuses_what_cannot_become_an_ssh_argument_and_stops_at_a_silent_address() {
        let bad = Knock {
            host: "-oProxyCommand=x".into(),
            ..target(None)
        };

        assert!(matches!(
            knock(&bad, |_, _| unreachable!(), |_| unreachable!()),
            Reach::Failed(Phrase::SetupHost { .. })
        ));
        assert_eq!(
            knock(
                &target(None),
                |_, _| AddressReach::Failed(ReachFailure::Refused),
                |_| unreachable!()
            ),
            Reach::Failed(Phrase::ReachRefused {
                host: "203.0.113.10".into(),
                port: 2222
            })
        );
        assert_eq!(
            knock(
                &target(None),
                |_, _| AddressReach::Reached {
                    ms: 41,
                    software: "OpenSSH_9.6p1".into()
                },
                |_| Access::Password
            ),
            Reach::Reached {
                software: "OpenSSH_9.6p1".into(),
                ms: 41,
                access: Access::Password
            }
        );
    }
}
