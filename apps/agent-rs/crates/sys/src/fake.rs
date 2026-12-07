use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};

use time::OffsetDateTime;
use time::macros::datetime;

use crate::error::Sentinel;
use crate::{Command, Entry, Error, ExitError, Node, Output, Ranged, Result, Sys, describe};

mod context;
mod dev;
mod files;
mod mcp;
mod mise;
mod plugin;
mod programs;

pub use context::SysContext;

/// The fake's clock until a test moves it.
pub const EPOCH: OffsetDateTime = datetime!(2026-09-04 12:00 UTC);

/// What curl writes when no test chose a body; the fake's vendors publish its digest.
pub const DOWNLOADED: &str = "downloaded\n";

pub const MISE_VERSION: &str = "2026.9.4";

/// The real mise reads this back to know every tool's default.
pub const MISE_GLOBAL_CONFIG: &str = "/home/dev/.config/mise/config.toml";

/// Served by a URL apt pins no key for.
pub const UNKNOWN_SIGNER: &str = "0000000000000000000000000000000000000000";

/// What tailscale status answers once up has run.
pub const JOINED: &str = r#"{"BackendState":"Running","Self":{"HostName":"pupitre-srv","DNSName":"pupitre-srv.tail1234.ts.net.","UserID":1},"User":{"1":{"LoginName":"jordan@example.org"}}}"#;

/// A type bit in `modes`, as S_IFIFO: the path is listed as special and never read.
pub const MODE_NAMED_PIPE: u32 = 0o010000;

const MODE_TYPE: u32 = 0o170000;

pub fn digest(body: impl AsRef<[u8]>) -> String {
    use sha2::Digest as _;

    sha2::Sha256::digest(body.as_ref()).iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnitState {
    #[default]
    Absent,
    Inactive,
    Active,
    Failed,
}

impl UnitState {
    pub fn as_str(self) -> &'static str {
        match self {
            UnitState::Absent => "",
            UnitState::Inactive => "inactive",
            UnitState::Active => "active",
            UnitState::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FakeView {
    pub window: String,
    pub attached: i64,
    /// None reads as the fake's clock.
    pub created: Option<OffsetDateTime>,
}

/// Units as ps prints them: RSS in kilobytes, etimes in seconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proc {
    pub pid: i64,
    pub ppid: i64,
    pub rss: i64,
    pub cpu: f64,
    pub etimes: i64,
    pub user: String,
    pub comm: String,
    pub args: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Firewall {
    pub active: bool,
    pub incoming: String,
    pub outgoing: String,
    pub rules: Vec<String>,
    pub comments: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TailscalePrefs {
    pub hostname: String,
    pub ssh: bool,
}

/// Called with every command before it is answered, the fake unlocked: it may change the fake or run commands of its own.
pub type Observer = Arc<dyn Fn(&Command) + Send + Sync>;

/// The machine a FakeSys plays; tests read and seed it through `FakeSys::lock`.
pub struct FakeState {
    pub files: BTreeMap<String, Vec<u8>>,
    pub modes: BTreeMap<String, u32>,
    pub owners: BTreeMap<String, String>,
    pub dirs: BTreeSet<String>,
    pub packages: BTreeMap<String, String>,
    pub upgrades: BTreeMap<String, String>,
    pub units: BTreeMap<String, UnitState>,
    pub restarts: BTreeMap<String, usize>,
    pub replies: BTreeMap<String, String>,
    pub answers: BTreeMap<String, String>,
    pub refusals: BTreeMap<String, String>,
    pub failures: BTreeMap<String, String>,
    /// Keyed by a command-line fragment, where failures is keyed by program.
    pub line_failures: BTreeMap<String, String>,
    pub once: BTreeMap<String, String>,
    pub users: BTreeMap<String, String>,
    pub groups: BTreeMap<String, Vec<String>>,
    pub tools: BTreeMap<String, String>,
    pub versions: BTreeMap<String, Vec<String>>,
    pub sessions: BTreeSet<String>,
    /// Sessions holding a window linked from another, by session name.
    pub views: BTreeMap<String, FakeView>,
    pub windows: BTreeMap<String, i64>,
    /// Extra windows opened under one name, by pid: tmux keeps each and refuses the name as ambiguous.
    pub twins: BTreeMap<String, Vec<i64>>,
    pub provides: BTreeMap<String, String>,
    /// A second pane the user split off, which list-panes prints after the window's own.
    pub split: BTreeSet<String>,
    /// The environment fingerprint each window holds as its @pupitre_env option.
    pub window_env: BTreeMap<String, String>,
    /// Windows not listed here move at the fake's clock.
    pub activity: BTreeMap<String, OffsetDateTime>,
    pub dead: BTreeMap<String, i64>,
    pub binds: BTreeMap<String, i64>,
    pub backends: BTreeMap<i64, String>,
    pub listen: BTreeSet<i64>,
    pub uptimes: BTreeMap<i64, i64>,
    pub firewall: Firewall,
    pub observe: Option<Observer>,
    pub tailnet: bool,
    pub prefs: TailscalePrefs,
    pub procs: BTreeMap<i64, Proc>,
    pub stubborn: BTreeSet<i64>,
    pub links: BTreeMap<String, String>,
    pub archives: BTreeMap<String, Vec<String>>,
    pub extensions: BTreeMap<String, String>,
    pub times: BTreeMap<String, OffsetDateTime>,
    pub signals: Vec<String>,
    pub now: OffsetDateTime,
    /// Each command as it was asked, without its streamed input or output.
    pub calls: Vec<Command>,
    pub mutations: Vec<String>,
    pub updates: usize,
    /// Streamed input each command read, keyed by its command line.
    pub fed: BTreeMap<String, Vec<u8>>,
    /// Source URL of each file curl wrote, keyed by path.
    pub fetched: BTreeMap<String, String>,
    /// Keys a URL serves instead of the ones apt pins for it: how a test serves a forged key.
    pub signers: BTreeMap<String, Vec<String>>,
}

impl Default for FakeState {
    fn default() -> FakeState {
        FakeState {
            files: BTreeMap::new(),
            modes: BTreeMap::new(),
            owners: BTreeMap::new(),
            dirs: BTreeSet::new(),
            packages: BTreeMap::new(),
            upgrades: BTreeMap::new(),
            units: BTreeMap::new(),
            restarts: BTreeMap::new(),
            replies: BTreeMap::new(),
            answers: BTreeMap::new(),
            refusals: BTreeMap::new(),
            failures: BTreeMap::new(),
            line_failures: BTreeMap::new(),
            once: BTreeMap::new(),
            users: BTreeMap::from([("root".to_string(), "/root".to_string())]),
            groups: BTreeMap::new(),
            tools: BTreeMap::new(),
            versions: BTreeMap::new(),
            sessions: BTreeSet::new(),
            views: BTreeMap::new(),
            windows: BTreeMap::new(),
            twins: BTreeMap::new(),
            provides: BTreeMap::new(),
            split: BTreeSet::new(),
            window_env: BTreeMap::new(),
            activity: BTreeMap::new(),
            dead: BTreeMap::new(),
            binds: BTreeMap::new(),
            backends: BTreeMap::new(),
            listen: BTreeSet::new(),
            uptimes: BTreeMap::new(),
            firewall: Firewall::default(),
            observe: None,
            tailnet: false,
            prefs: TailscalePrefs::default(),
            procs: BTreeMap::new(),
            stubborn: BTreeSet::new(),
            links: BTreeMap::new(),
            archives: BTreeMap::new(),
            extensions: BTreeMap::new(),
            times: BTreeMap::new(),
            signals: Vec::new(),
            now: EPOCH,
            calls: Vec::new(),
            mutations: Vec::new(),
            updates: 0,
            fed: BTreeMap::new(),
            fetched: BTreeMap::new(),
            signers: BTreeMap::new(),
        }
    }
}

/// A machine in memory, shared by every clone: the Sys handed to the code under test and the state the test reads back.
#[derive(Clone, Default)]
pub struct FakeSys(Arc<Mutex<FakeState>>);

impl FakeSys {
    pub fn new() -> FakeSys {
        FakeSys::default()
    }

    /// Never held across a call into the code under test, or that code would wait on the test.
    pub fn lock(&self) -> MutexGuard<'_, FakeState> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn created(&self, root: &str, rel: &str, owner: &str) -> Result<Created> {
        let path = self.lock().prepare_create(root, rel)?;

        Ok(Created { fake: self.clone(), path, owner: owner.to_string(), content: Vec::new() })
    }

    fn execute(&self, cmd: Command) -> Result<Output> {
        let observe = {
            let mut state = self.lock();
            state.calls.push(copy(&cmd));
            state.observe.clone()
        };

        if let Some(observe) = observe {
            observe(&cmd);
        }

        let outcome = self.lock().respond(&cmd);

        match outcome {
            Outcome::Answered(result) => result,
            Outcome::Exec(inner) => self.execute(inner),
        }
    }
}

enum Outcome {
    Answered(Result<Output>),
    /// mise exec: the program after -- runs as a command of its own, recorded and observed.
    Exec(Command),
}

fn copy(cmd: &Command) -> Command {
    Command {
        user: cmd.user.clone(),
        argv: cmd.argv.clone(),
        env: cmd.env.clone(),
        dir: cmd.dir.clone(),
        stdin: cmd.stdin.clone(),
        stdin_path: cmd.stdin_path.clone(),
        input: None,
        output: None,
        timeout: cmd.timeout,
        context: cmd.context.clone(),
    }
}

impl FakeState {
    pub fn spawn(&mut self, mut proc: Proc) {
        if proc.user.is_empty() {
            proc.user = "dev".to_string();
        }

        if proc.comm.is_empty() {
            proc.comm = base(&field(&proc.args, 0)).to_string();
        }

        self.procs.insert(proc.pid, proc);
    }

    pub fn alive(&self, pid: i64) -> bool {
        self.procs.contains_key(&pid)
    }

    pub fn fail_package(&mut self, pkg: &str, stderr: &str) {
        self.failures.insert(format!("apt:{pkg}"), stderr.to_string());
    }

    /// An answer keyed by a command-line fragment wins over the reply keyed by the program.
    pub fn answer(&mut self, fragment: &str, stdout: &str) {
        self.answers.insert(fragment.to_string(), stdout.to_string());
    }

    /// Prints the output and still exits 1, as a sign-in check does when nobody is signed in.
    pub fn refuse(&mut self, fragment: &str, stdout: &str) {
        self.refusals.insert(fragment.to_string(), stdout.to_string());
    }

    pub fn fail_program(&mut self, program: &str, stderr: &str) {
        self.failures.insert(program.to_string(), stderr.to_string());
    }

    pub fn fail_line(&mut self, fragment: &str, stderr: &str) {
        self.line_failures.insert(fragment.to_string(), stderr.to_string());
    }

    /// Only the next call fails, like a reload that fails then succeeds on the previous configuration.
    pub fn fail_once(&mut self, program: &str, stderr: &str) {
        self.once.insert(program.to_string(), stderr.to_string());
    }

    pub fn env_value(&self, key: &str) -> String {
        let content = self.files.get("/etc/pupitre/env").map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default();

        content
            .split('\n')
            .find_map(|line| line.split_once('=').filter(|(name, _)| *name == key).map(|(_, value)| value.to_string()))
            .unwrap_or_default()
    }

    pub fn commands(&self) -> Vec<String> {
        self.calls.iter().map(describe).collect()
    }

    pub fn fed_to(&self, fragment: &str) -> Option<Vec<u8>> {
        self.fed.iter().find(|(line, _)| line.contains(fragment)).map(|(_, fed)| fed.clone())
    }

    fn respond(&mut self, cmd: &Command) -> Outcome {
        let Some(program) = cmd.argv.first() else {
            return Outcome::Answered(Err(Error::message("empty command")));
        };

        if let Some(stderr) = self.failures.get(program) {
            return Outcome::Answered(fail(program, &stderr.clone()));
        }

        if let Some(stderr) = self.once.remove(program) {
            return Outcome::Answered(fail(program, &stderr));
        }

        let line = cmd.argv.join(" ");

        if let Some(stderr) =
            self.line_failures.iter().find(|(fragment, _)| line.contains(fragment.as_str())).map(|(_, stderr)| stderr.clone())
        {
            return Outcome::Answered(fail(program, &stderr));
        }

        // A whole-argv reply wins: some programs answer per argument, like df on two paths.
        if let Some(reply) = self.replies.get(&line) {
            return Outcome::Answered(Ok(printed(reply)));
        }

        // The longest fragment wins: several may match one line.
        let best = self.answers.iter().filter(|(fragment, _)| line.contains(fragment.as_str())).max_by_key(|(fragment, _)| fragment.len());
        if let Some((_, stdout)) = best {
            return Outcome::Answered(Ok(printed(stdout)));
        }

        if let Some(stdout) = self.refusals.iter().find(|(fragment, _)| line.contains(fragment.as_str())).map(|(_, stdout)| stdout.clone())
        {
            return Outcome::Answered(Err(Error::Exit {
                exit: ExitError { program: program.clone(), code: 1, stderr: String::new() },
                output: Output { stdout, stderr: String::new(), code: 1 },
            }));
        }

        if base(program) == "mise" && matches!(cmd.argv.get(1).map(String::as_str), Some("x" | "exec")) {
            return self.mise_exec(cmd);
        }

        Outcome::Answered(self.program(cmd))
    }

    fn program(&mut self, cmd: &Command) -> Result<Output> {
        let program = base(&cmd.argv[0]);
        let args = &cmd.argv[1..];

        // The downloaded Claude Code binary installs itself under ~/.local like the real one.
        if program.starts_with("claude-") && args.first().is_some_and(|verb| verb == "install") {
            return self.claude_install(&cmd.user);
        }

        if args.len() > 1 && args[0] == "mcp" {
            return self.mcp(cmd);
        }

        if args.len() > 1 && args[0] == "plugin" && program == "claude" {
            return self.plugin(cmd);
        }

        match program {
            "dpkg-query" => self.dpkg_query(args),
            "apt-get" => self.apt_get(args),
            "systemctl" => self.systemctl(args),
            "id" => self.id(args),
            "useradd" => self.useradd(args),
            "usermod" => self.usermod(args),
            "ufw" => self.ufw(args),
            "curl" => self.curl(args),
            "mise" => self.mise(args),
            "tmux" => self.tmux(args),
            "ss" => Ok(self.ss()),
            "ps" => Ok(self.ps(args)),
            "find" => Ok(self.find(args)),
            "ln" => self.ln(args),
            "readlink" => self.readlink(args),
            "gpg" => self.gpg(args),
            "tar" => self.tar(cmd),
            "gunzip" => self.gunzip(args),
            "unzip" => self.unzip(args),
            "gzip" => self.gzip(cmd),
            "sysctl" => self.sysctl(args),
            "chmod" => self.chmod(args),
            "rm" => Ok(self.rm(args)),
            "sha256sum" => self.sha256sum(args),
            "fallocate" => self.fallocate(args),
            "code-server" => Ok(self.code_server(args)),
            "google-chrome-stable" | "chromium" | "chromium-browser" => self.chrome(args),
            "tailscale" => Ok(self.tailscale(args)),
            "sshd" => Ok(self.sshd(args)),
            "pg_dump" | "mysqldump" | "mongodump" => Ok(self.dump(args)),
            _ => Ok(printed(self.replies.get(program).map(String::as_str).unwrap_or_default())),
        }
    }

    fn mutate(&mut self, description: impl Into<String>) {
        self.mutations.push(description.into());
    }
}

fn printed(stdout: &str) -> Output {
    Output { stdout: stdout.to_string(), ..Output::default() }
}

fn fail(program: &str, stderr: &str) -> Result<Output> {
    let code = if program == "apt-get" { 100 } else { 1 };

    Err(Error::Exit {
        exit: ExitError { program: program.to_string(), code, stderr: stderr.to_string() },
        output: Output { stdout: String::new(), stderr: stderr.to_string(), code },
    })
}

/// The program's own name, whatever folder it was called from.
fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn field(line: &str, index: usize) -> String {
    line.split_whitespace().nth(index).unwrap_or_default().to_string()
}

fn after(args: &[String], index: usize) -> &str {
    args.get(index + 1).map(String::as_str).unwrap_or_default()
}

fn refused(op: &str, path: &str, sentinel: Sentinel) -> Error {
    Error::io(op, path, sentinel.into())
}

fn errno(op: &str, path: &str, code: i32) -> Error {
    Error::io(op, path, io::Error::from_raw_os_error(code))
}

impl Sys for FakeSys {
    fn run(&self, mut cmd: Command) -> Result<Output> {
        if let Some(mut input) = cmd.input.take() {
            let mut fed = Vec::new();
            let _ = input.read_to_end(&mut fed);
            self.lock().fed.insert(cmd.argv.join(" "), fed);
        }

        let sink = cmd.output.take();
        let mut result = self.execute(cmd);

        let Some(mut sink) = sink else {
            return result;
        };

        let out = match &mut result {
            Ok(out) => out,
            Err(Error::Exit { output, .. }) => output,
            Err(_) => return result,
        };

        if !out.stdout.is_empty() {
            sink.write_all(out.stdout.as_bytes())?;
            out.stdout.clear();
        }

        result
    }

    fn stream(&self, cmd: Command, emit: &mut dyn FnMut(&str)) -> Result<()> {
        let out = self.run(cmd)?;

        for line in out.stdout.trim_end_matches('\n').split('\n') {
            if !line.is_empty() {
                emit(line);
            }
        }

        Ok(())
    }

    fn read_file(&self, path: &str) -> Result<Vec<u8>> {
        self.lock().read_file(path)
    }

    fn read_file_in(&self, root: &str, rel: &str) -> Result<Vec<u8>> {
        self.lock().read_file_in(root, rel)
    }

    fn list_in(&self, root: &str, rel: &str) -> Result<Vec<Node>> {
        self.lock().list_in(root, rel)
    }

    fn stat_in(&self, root: &str, rel: &str) -> Result<Node> {
        self.lock().stat_in(root, rel)
    }

    fn write_file_in(&self, root: &str, rel: &str, owner: &str, data: &[u8]) -> Result<()> {
        self.lock().write_file_in(root, rel, owner, data)
    }

    fn mkdir_in(&self, root: &str, rel: &str, owner: &str) -> Result<()> {
        self.lock().mkdir_in(root, rel, owner)
    }

    fn rename_in(&self, root: &str, from: &str, to: &str) -> Result<()> {
        self.lock().rename_in(root, from, to)
    }

    fn remove_in(&self, root: &str, rel: &str, recursive: bool) -> Result<()> {
        self.lock().remove_in(root, rel, recursive)
    }

    /// The content lands when the writer is dropped, as the Go fake's lands on Close.
    fn create_in(&self, root: &str, rel: &str, owner: &str) -> Result<Box<dyn Write + Send>> {
        Ok(Box::new(self.created(root, rel, owner)?))
    }

    /// Like the Go fake's writer, it has no Sync, and Close lands the content.
    fn create_in_file(&self, root: &str, rel: &str, owner: &str) -> Result<Box<dyn crate::Created>> {
        Ok(Box::new(self.created(root, rel, owner)?))
    }

    fn read_dir(&self, path: &str) -> Result<Vec<Entry>> {
        self.lock().read_dir(path)
    }

    fn write_file(&self, path: &str, data: &[u8], mode: u32) -> Result<()> {
        self.lock().write_file(path, data, mode)
    }

    fn append_file(&self, path: &str, data: &[u8], owner: &str) -> Result<()> {
        self.lock().append_file(path, data, owner)
    }

    fn stat(&self, path: &str) -> Result<(i64, OffsetDateTime)> {
        self.lock().stat(path)
    }

    fn remove(&self, path: &str) -> Result<()> {
        self.lock().remove(path)
    }

    fn exists(&self, path: &str) -> Result<bool> {
        self.lock().exists(path)
    }

    fn chown(&self, path: &str, user: &str, group: &str) -> Result<()> {
        self.lock().chown(path, user, group)
    }

    fn owner(&self, path: &str) -> Result<String> {
        self.lock().owner(path)
    }

    fn mkdir_all(&self, path: &str, mode: u32) -> Result<()> {
        self.lock().mkdir_all(path, mode)
    }

    fn signal(&self, pid: i32, owner: &str, signal: i32) -> Result<()> {
        self.lock().signal(i64::from(pid), owner, signal)
    }

    fn ranged(&self) -> Option<&dyn Ranged> {
        Some(self)
    }
}

impl Ranged for FakeSys {
    fn read_tail(&self, path: &str, max: i64) -> Result<Vec<u8>> {
        self.lock().read_tail(path, max)
    }

    fn read_from(&self, path: &str, offset: i64) -> Result<Vec<u8>> {
        self.lock().read_from(path, offset)
    }
}

struct Created {
    fake: FakeSys,
    path: String,
    owner: String,
    content: Vec<u8>,
}

impl Write for Created {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.content.extend_from_slice(buf);

        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl crate::Created for Created {
    fn sync_all(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn close(self: Box<Self>) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Created {
    fn drop(&mut self) {
        let mut state = self.fake.lock();
        let now = state.now;

        state.files.insert(self.path.clone(), std::mem::take(&mut self.content));
        state.modes.insert(self.path.clone(), 0o600);
        state.times.insert(self.path.clone(), now);

        if !self.owner.is_empty() {
            state.owners.insert(self.path.clone(), format!("{0}:{0}", self.owner));
        }

        state.mutate(format!("write {}", self.path));
    }
}

#[cfg(test)]
mod tests;
