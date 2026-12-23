use std::fmt;
use std::io::{self, Read, Write};
use std::time::Duration;

use gocompat::context::Context as Channel;
use time::OffsetDateTime;

mod curl;
mod error;
mod real;
mod signal;
mod trusted;

pub mod apt;
pub mod env;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod file;
pub mod host;
pub mod lock;
pub mod net;
pub mod systemd;
pub mod ufw;
pub mod user;

pub use curl::{curl_file, curl_redirect, curl_text};
pub use error::{Error, Sentinel};
pub use real::Real;

/// Go's path.Join, Clean, Dir and Base, for paths the agent composes from its configuration.
pub mod path {
    pub use crate::real::path::{base, clean, dir, join};
}

/// os.Root: every name resolved one component at a time under an opened folder, never followed out of it.
pub mod root {
    pub use crate::real::root::{Info, Root};
}

/// Caps an unbounded command, so a stuck apt run or download fails with a reason instead of hanging.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Leaves an existing file at its mode; a new one gets DEFAULT_MODE.
pub const KEEP_MODE: u32 = 0;
pub const DEFAULT_MODE: u32 = 0o644;

#[derive(Default)]
pub struct Command {
    pub user: String,
    pub argv: Vec<String>,
    pub env: Vec<String>,
    pub dir: String,
    pub stdin: Vec<u8>,
    pub stdin_path: String,
    /// Streamed, so a multi-gigabyte dump never sits in memory.
    pub input: Option<Box<dyn Read + Send>>,
    pub output: Option<Box<dyn Write + Send>>,
    pub timeout: Option<Duration>,
    pub context: Option<Channel>,
}

impl Command {
    pub fn new<S: AsRef<str>>(argv: &[S]) -> Command {
        Command { argv: argv.iter().map(|word| word.as_ref().to_string()).collect(), ..Default::default() }
    }

    pub fn by(mut self, user: &str) -> Command {
        self.user = user.to_string();

        self
    }
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&describe(self))
    }
}

/// Runs below every service on the machine: lowest CPU and I/O priority.
pub fn idle<S: AsRef<str>>(argv: &[S]) -> Vec<String> {
    ["nice", "-n", "10", "ionice", "-c3"]
        .iter()
        .map(|word| word.to_string())
        .chain(argv.iter().map(|word| word.as_ref().to_string()))
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExitError {
    pub program: String,
    pub code: i32,
    pub stderr: String,
}

/// Wording stays language-neutral: this text is interpolated into localized catalogue messages.
impl fmt::Display for ExitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let detail = self.stderr.trim();
        if detail.is_empty() {
            return write!(f, "{}: exit {}", self.program, self.code);
        }

        write!(f, "{}: exit {}: {}", self.program, self.code, last_lines(detail, 3))
    }
}

/// A symlink is never a dir here: descending one could walk out of its parent's folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
}

pub const NODE_FILE: &str = "file";
pub const NODE_DIR: &str = "dir";
pub const NODE_LINK: &str = "link";
/// A pipe, a socket or a device: listed, never read.
pub const NODE_SPECIAL: &str = "special";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    pub kind: &'static str,
    pub size_bytes: i64,
    pub modified_at: OffsetDateTime,
    /// Permission bits, setuid, setgid and sticky included: Go's FileMode.Perm() is `mode & 0o777`.
    pub mode: u32,
}

pub type Result<T> = std::result::Result<T, Error>;

pub trait Sys: Send + Sync {
    fn run(&self, cmd: Command) -> Result<Output>;
    /// The timeout ends the stream and is not an error.
    fn stream(&self, cmd: Command, emit: &mut dyn FnMut(&str)) -> Result<()>;
    fn read_file(&self, path: &str) -> Result<Vec<u8>>;
    /// Refuses a path leaving root, symlinks included: root must never follow a link a user planted.
    fn read_file_in(&self, root: &str, rel: &str) -> Result<Vec<u8>>;
    /// A link is listed as a link, never as its target.
    fn list_in(&self, root: &str, rel: &str) -> Result<Vec<Node>>;
    /// The first entries by name, and whether more follow: only those kept are described, however large the folder.
    fn list_first_in(&self, root: &str, rel: &str, max: usize) -> Result<(Vec<Node>, bool)> {
        let mut nodes = self.list_in(root, rel)?;
        let more = nodes.len() > max;

        nodes.sort_by(|a, b| a.name.cmp(&b.name));
        nodes.truncate(max);

        Ok((nodes, more))
    }
    /// A link is reported as one but described by its target, refused when that target lies outside root.
    fn stat_in(&self, root: &str, rel: &str) -> Result<Node>;
    /// Atomic; an existing file keeps its owner and mode, a new one goes to owner; a link leaving root is refused.
    fn write_file_in(&self, root: &str, rel: &str, owner: &str, data: &[u8]) -> Result<()>;
    fn mkdir_in(&self, root: &str, rel: &str, owner: &str) -> Result<()>;
    fn rename_in(&self, root: &str, from: &str, to: &str) -> Result<()>;
    fn remove_in(&self, root: &str, rel: &str, recursive: bool) -> Result<()>;
    /// remove_in with recursive, telling how many entries went: counted on the way, never by a walk beforehand.
    fn remove_all_in(&self, root: &str, rel: &str) -> Result<i64> {
        let held = entries_below(self, root, rel);
        self.remove_in(root, rel, true)?;

        Ok(held + 1)
    }
    /// Replaces whatever stood at the name, a link included, without writing through it.
    fn create_in(&self, root: &str, rel: &str, owner: &str) -> Result<Box<dyn Write + Send>>;
    /// create_in with the file's Sync and Close, whose errors Go's callers report.
    fn create_in_file(&self, root: &str, rel: &str, owner: &str) -> Result<Box<dyn Created>> {
        Ok(Box::new(Unsynced(self.create_in(root, rel, owner)?)))
    }
    fn read_dir(&self, path: &str) -> Result<Vec<Entry>>;
    /// Like append_file, chown, mkdir_all and remove: follows a link only if root owns it and its folder; a user's file stays theirs.
    fn write_file(&self, path: &str, data: &[u8], mode: u32) -> Result<()>;
    /// Creates a missing file for owner, as that user's own tee would, and refuses a link at the path.
    fn append_file(&self, path: &str, data: &[u8], owner: &str) -> Result<()>;
    /// Refuses a symlink, so a listing never follows one out of its folder.
    fn stat(&self, path: &str) -> Result<(i64, OffsetDateTime)>;
    fn remove(&self, path: &str) -> Result<()>;
    fn exists(&self, path: &str) -> Result<bool>;
    fn chown(&self, path: &str, user: &str, group: &str) -> Result<()>;
    fn owner(&self, path: &str) -> Result<String>;
    fn mkdir_all(&self, path: &str, mode: u32) -> Result<()>;
    /// With an owner, reaches the process only while it runs as that account, sparing a recycled pid.
    fn signal(&self, pid: i32, owner: &str, signal: i32) -> Result<()>;

    /// For journals that grow for days; a Sys without it is read whole and cut by the caller.
    fn ranged(&self) -> Option<&dyn Ranged> {
        None
    }
}

fn entries_below(sys: &(impl Sys + ?Sized), root: &str, rel: &str) -> i64 {
    let listed = sys.list_in(root, rel).unwrap_or_default();
    let below: i64 =
        listed.iter().filter(|node| node.kind == NODE_DIR).map(|node| entries_below(sys, root, &path::join(&[rel, &node.name]))).sum();

    listed.len() as i64 + below
}

/// The io.WriteCloser create_in_file hands back, *os.File's Sync included.
pub trait Created: Write + Send {
    fn sync_all(&mut self) -> io::Result<()>;
    fn close(self: Box<Self>) -> io::Result<()>;
}

/// A writer without Sync: Go's `out.(interface{ Sync() error })` finds none and skips it.
struct Unsynced(Box<dyn Write + Send>);

impl Write for Unsynced {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Created for Unsynced {
    fn sync_all(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn close(mut self: Box<Self>) -> io::Result<()> {
        self.0.flush()
    }
}

pub trait Ranged {
    fn read_tail(&self, path: &str, max: i64) -> Result<Vec<u8>>;
    /// A file shorter than offset was truncated and is read from its start.
    fn read_from(&self, path: &str, offset: i64) -> Result<Vec<u8>>;
}

pub trait Context {
    fn sys(&self) -> &dyn Sys;
    /// One already formatted line of the run's journal.
    fn log(&self, line: &str);
    fn once(&self, key: &str, body: &mut dyn FnMut() -> Result<()>) -> Result<()>;
}

pub fn exec(ctx: &dyn Context, cmd: Command) -> Result<Output> {
    ctx.log(&format!("$ {}", describe(&cmd)));

    let result = ctx.sys().run(cmd);
    let out = match &result {
        Ok(out) => out.clone(),
        Err(error) => error.output().cloned().unwrap_or_default(),
    };

    for line in format!("{}\n{}", out.stdout, out.stderr).trim().split('\n') {
        if !line.is_empty() {
            ctx.log(&format!("  {line}"));
        }
    }

    result
}

pub fn describe(cmd: &Command) -> String {
    let mut text = cmd.argv.join(" ");

    if !cmd.stdin_path.is_empty() {
        text = format!("{text} < {}", cmd.stdin_path);
    }

    if !cmd.user.is_empty() && cmd.user != "root" {
        text = format!("({}) {text}", cmd.user);
    }

    text
}

fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let start = lines.len().saturating_sub(count);

    lines[start..].join(" / ")
}

/// One word for a POSIX shell, whatever it holds.
pub fn shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Error {
        Error::Io { op: String::new(), path: String::new(), source: error }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_exit_error_says_the_last_lines_of_stderr() {
        let error = ExitError { program: "apt-get".into(), code: 100, stderr: "a\nb\nc\nd\n".into() };

        assert_eq!(error.to_string(), "apt-get: exit 100: b / c / d");
        assert_eq!(ExitError { program: "x".into(), code: 1, stderr: " ".into() }.to_string(), "x: exit 1");
    }

    #[test]
    fn describe_names_the_user_and_the_input() {
        let cmd = Command { stdin_path: "/tmp/dump".into(), ..Command::new(&["psql", "app"]).by("postgres") };

        assert_eq!(describe(&cmd), "(postgres) psql app < /tmp/dump");
        assert_eq!(describe(&Command::new(&["true"]).by("root")), "true");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(idle(&["tar", "c"])[..5], ["nice", "-n", "10", "ionice", "-c3"]);
    }
}
