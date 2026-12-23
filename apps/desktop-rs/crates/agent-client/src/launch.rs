use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use crate::error::Refusal;

/// Sessions opened side by side for browsing, so a listing never waits behind the preview of a large image.
pub const FILES_LANES: u8 = 2;
/// Folders emptied at once; the next one waits. sshd takes ten sessions on one connection, all purposes together.
pub const REMOVAL_LANES: u8 = 3;

/// Separate channels so a gesture never waits behind a long command, the beat, or a followed journal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Purpose {
    Control,
    Work,
    Beat,
    Follow,
    Privileged,
    Files(u8),
    Removal(u8),
}

impl Purpose {
    pub const ALL: [Self; 10] = [
        Self::Control,
        Self::Beat,
        Self::Files(0),
        Self::Work,
        Self::Follow,
        Self::Privileged,
        Self::Files(1),
        Self::Removal(0),
        Self::Removal(1),
        Self::Removal(2),
    ];

    /// The sessions a call of this purpose may take, the least busy first come.
    pub fn lanes(self) -> Vec<Self> {
        match self {
            Self::Files(_) => (0..FILES_LANES).map(Self::Files).collect(),
            Self::Removal(_) => (0..REMOVAL_LANES).map(Self::Removal).collect(),
            other => vec![other],
        }
    }

    /// Opened for a gesture and closed once idle: root, and every session beside the first of its kind.
    pub fn passing(self) -> bool {
        matches!(self, Self::Privileged | Self::Removal(_))
            || matches!(self, Self::Files(lane) if lane > 0)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Control => "control",
            Self::Work => "work",
            Self::Beat => "beat",
            Self::Follow => "follow",
            Self::Privileged => "privileged",
            Self::Files(_) => "files",
            Self::Removal(_) => "removal",
        }
    }
}

/// sudo prints this before each password read: a second one means the first password was refused.
pub const SUDO_PROMPT: &str = "pupitre-sudo:";

const PRIVILEGED_SERVE: &str = "pupitred serve --privileged";

/// On a server with passwordless sudo the shell swallows the password line so it never reaches pupitred.
pub fn privileged_serve_as(user: &str) -> String {
    if user == "root" {
        return PRIVILEGED_SERVE.to_owned();
    }

    format!(
        "if sudo -n true 2>/dev/null; then IFS= read -r p; exec sudo -n {PRIVILEGED_SERVE}; fi; exec sudo -S -p '{SUDO_PROMPT}' {PRIVILEGED_SERVE}"
    )
}

/// What `ssh` is given to reach one server: the host part of the command line and what runs there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshTarget {
    pub args: Vec<String>,
    pub remote: String,
}

pub struct Spawned {
    pub stdin: Box<dyn Write + Send>,
    pub stdout: Box<dyn Read + Send>,
    pub stderr: Box<dyn Read + Send>,
    pub kill: Box<dyn FnMut() + Send>,
    /// Called once its output has ended, so an ssh that is gone never lingers as a zombie.
    pub reap: Box<dyn FnOnce() + Send>,
}

pub trait Launcher: Send + Sync {
    fn launch(&self, server: &str, purpose: Purpose) -> Result<Spawned, Refusal>;
}

type Resolve = dyn Fn(&str, Purpose) -> Option<SshTarget> + Send + Sync;

/// ssh forwards only fds 0-2, so everything rides stdin and stdout; an unknown server is refused, never guessed.
pub struct SshLauncher {
    program: PathBuf,
    resolve: Box<Resolve>,
    preamble: Box<Preamble>,
}

type Preamble = dyn Fn(&str, Purpose) -> Option<String> + Send + Sync;

impl SshLauncher {
    pub fn new(
        program: impl Into<PathBuf>,
        resolve: impl Fn(&str, Purpose) -> Option<SshTarget> + Send + Sync + 'static,
    ) -> Self {
        Self {
            program: program.into(),
            resolve: Box::new(resolve),
            preamble: Box::new(|_, _| None),
        }
    }

    /// The sudo password, written on the first line and nowhere else: never an argument, never traced.
    pub fn with_preamble(
        mut self,
        preamble: impl Fn(&str, Purpose) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.preamble = Box::new(preamble);
        self
    }

    pub fn command_line(target: &SshTarget) -> Vec<String> {
        let mut args = vec![
            "-o".to_owned(),
            "BatchMode=yes".to_owned(),
            "-o".to_owned(),
            "ServerAliveInterval=15".to_owned(),
        ];

        args.extend(target.args.iter().cloned());
        args.push(target.remote.clone());

        args
    }
}

impl Launcher for SshLauncher {
    fn launch(&self, server: &str, purpose: Purpose) -> Result<Spawned, Refusal> {
        let target = (self.resolve)(server, purpose).ok_or(Refusal::UnknownServer)?;
        let args = Self::command_line(&target);

        log::debug!("agent ssh {server} {}: {args:?}", purpose.as_str());

        let mut child = Command::new(&self.program)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| Refusal::Dropped {
                detail: error.to_string(),
            })?;

        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let (Some(mut stdin), Some(stdout), Some(stderr)) = (stdin, stdout, stderr) else {
            let _ = child.kill();

            return Err(Refusal::Dropped {
                detail: "ssh started without its pipes".to_owned(),
            });
        };

        if let Some(preamble) = (self.preamble)(server, purpose)
            && let Err(error) = writeln!(stdin, "{preamble}")
        {
            let _ = child.kill();

            return Err(Refusal::Dropped {
                detail: error.to_string(),
            });
        }

        let killed: Arc<Mutex<Child>> = Arc::new(Mutex::new(child));
        let reaped = killed.clone();

        Ok(Spawned {
            stdin: Box::new(stdin),
            stdout: Box::new(stdout),
            stderr: Box::new(stderr),
            kill: Box::new(move || {
                if let Ok(mut child) = killed.lock() {
                    let _ = child.kill();
                }
            }),
            reap: Box::new(move || {
                if let Ok(mut child) = reaped.lock() {
                    let _ = child.wait();
                }
            }),
        })
    }
}
