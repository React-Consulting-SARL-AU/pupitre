use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use contract::{ErrorCode, ProcessState};
use i18n::t;
use regex::Regex;
use sha2::{Digest, Sha256};
use sys::{Command, Context, file, user};
use time::OffsetDateTime;

mod view;

pub use view::attach;

pub const DEFAULT_SESSION: &str = "pupitre";
pub const DEFAULT_USER: &str = "dev";
pub const DEFAULT_LINES: usize = 120;

const UP_MARKER: &str = "=== pupitre up ";
const DOWN_MARKER: &str = "=== pupitre down ";

/// Passed through the environment, never a shell's quoting, so what the app declared is what runs.
const COMMAND_KEY: &str = "PUPITRE_CMD";

/// A window option dies with its window, so a fingerprint never outlives the process it describes.
const ENV_OPTION: &str = "@pupitre_env";

/// tmux leaves the status blank for a pane whose command died by a signal.
const SIGNALLED: i64 = -1;

/// Read from the end: a day-long journal would otherwise be read whole at every snapshot.
const TAIL_BYTES: usize = 256 * 1024;

/// A window nobody has looked at yet takes the session's size: a full-screen program would draw at 80×24.
const BORN_WIDTH: &str = "200";
const BORN_HEIGHT: &str = "50";

/// Rotated into one older copy past this size, so a process's journals stay under about twice it.
const JOURNAL_BYTES: usize = 4 << 20;
const ROTATED_SUFFIX: &str = ".1";

/// Terminal conditions only: a healthy Grails logs ERROR lines for minutes, which must not read as failed.
static FATAL: LazyLock<Regex> = LazyLock::new(|| {
    gocompat::regex::must(
        r"(?i)EADDRINUSE|address already in use|BUILD FAILED|FAILURE: Build failed|Web server failed to start|command not found|Cannot find module|exited with code",
    )
});

pub type Clock = Arc<dyn Fn() -> OffsetDateTime + Send + Sync>;

#[derive(Clone, Default)]
pub struct Options {
    pub session: String,
    pub user: String,
    pub log_dir: String,
    pub grace: Duration,
    pub now: Option<Clock>,
}

impl Options {
    pub fn resolved(&self) -> Options {
        let mut options = self.clone();

        if options.session.is_empty() {
            options.session = DEFAULT_SESSION.to_string();
        }

        if options.user.is_empty() {
            options.user = DEFAULT_USER.to_string();
        }

        if options.log_dir.is_empty() {
            options.log_dir = format!("{}/.pupitre/logs", user::home(&options.user));
        }

        if options.now.is_none() {
            options.now = Some(Arc::new(OffsetDateTime::now_utc));
        }

        options
    }

    /// A <project>/<process> window writes under a folder named after its project.
    pub fn log_path(&self, window: &str) -> String {
        format!("{}/{window}.log", self.resolved().log_dir)
    }

    fn now(&self) -> OffsetDateTime {
        self.now.as_ref().map_or_else(OffsetDateTime::now_utc, |now| now())
    }

    /// As the projects' user: a root tmux server is one their shell cannot attach to, and hands HOME=/root to every window.
    fn tmux<S: AsRef<str>>(&self, args: &[S]) -> Command {
        let argv: Vec<String> = std::iter::once("tmux").chain(args.iter().map(AsRef::as_ref)).map(str::to_string).collect();

        Command { user: self.user.clone(), argv, env: user::environment(&self.user), ..Command::default() }
    }
}

/// Gestures address the ID: after a failed stop, twins share the name, which tmux then refuses as ambiguous.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pane {
    pub id: String,
    pub pid: i64,
    pub dead: bool,
    pub status: i64,
    pub twins: Vec<String>,
    /// Empty for a window opened before the agent recorded one.
    pub env: String,
}

impl Pane {
    fn windows(&self) -> Vec<String> {
        std::iter::once(self.id.clone()).chain(self.twins.iter().cloned()).collect()
    }
}

/// One read of the machine for every window: tmux, the port table and ps once each, not once per process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collection {
    pub windows: BTreeMap<String, Pane>,
    pub listening: BTreeSet<i64>,
    pub uptime: BTreeMap<i64, i64>,
}

pub fn collect(ctx: &dyn Context, options: &Options) -> Collection {
    let options = options.resolved();

    let mut collected = Collection { windows: windows(ctx, &options), listening: sys::net::listening(ctx).0, uptime: BTreeMap::new() };

    let pids: Vec<String> = collected.windows.values().filter(|pane| !pane.dead).map(|pane| pane.pid.to_string()).collect();

    if !pids.is_empty() {
        collected.uptime = uptimes(ctx, &pids);
    }

    collected
}

impl Collection {
    pub fn running(&self, window: &str) -> bool {
        self.windows.get(window).is_some_and(|pane| !pane.dead)
    }

    pub fn exited(&self, window: &str) -> Option<i64> {
        self.windows.get(window).filter(|pane| pane.dead).map(|pane| pane.status)
    }

    pub fn env_changed(&self, window: &str, env: &[String]) -> bool {
        self.windows.get(window).is_some_and(|pane| !pane.dead && !pane.env.is_empty() && pane.env != fingerprint(env))
    }

    pub fn port_up(&self, port: i64) -> bool {
        self.listening.contains(&port)
    }

    /// Seen by a process whose port another window holds: that answer is not its own.
    pub fn without(&self, port: i64) -> Collection {
        let mut collection = self.clone();
        collection.listening.remove(&port);

        collection
    }

    pub fn pid(&self, window: &str) -> i64 {
        if !self.running(window) {
            return 0;
        }

        self.windows[window].pid
    }

    pub fn seconds(&self, window: &str) -> i64 {
        self.uptime.get(&self.pid(window)).copied().unwrap_or(0)
    }

    /// Keyed by pid: a process knows the pid it descends from, never the window's name.
    pub fn panes(&self) -> BTreeMap<i64, String> {
        self.windows.iter().filter(|(_, pane)| !pane.dead).map(|(name, pane)| (pane.pid, name.clone())).collect()
    }

    fn live_pids(&self) -> BTreeMap<String, i64> {
        self.windows.iter().filter(|(_, pane)| !pane.dead).map(|(name, pane)| (name.clone(), pane.pid)).collect()
    }
}

pub fn fingerprint(env: &[String]) -> String {
    let mut sorted = env.to_vec();
    sorted.sort();

    let sum = Sha256::digest(sorted.join("\n").as_bytes());

    sum[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn live_windows(ctx: &dyn Context, options: &Options) -> BTreeMap<String, i64> {
    Collection { windows: windows(ctx, &options.resolved()), ..Collection::default() }.live_pids()
}

/// A "|", never a tab, which tmux turns into "_" outside a UTF-8 locale; empty columns keep their place.
const PANES_SEPARATOR: char = '|';
const PANES_COLUMNS: usize = 6;

fn panes_format() -> String {
    format!("#{{window_id}}|#{{window_name}}|#{{pane_pid}}|#{{?pane_dead,dead,alive}}|#{{pane_dead_status}}|#{{{ENV_OPTION}}}")
}

/// A window's own pane prints first and a user's split after, so dedupe by id, never by pane index (tmux.conf may start at 1).
fn windows(ctx: &dyn Context, options: &Options) -> BTreeMap<String, Pane> {
    let mut open: BTreeMap<String, Pane> = BTreeMap::new();

    let Ok(out) = ctx.sys().run(options.tmux(&["list-panes", "-s", "-t", &session_target(options), "-F", &panes_format()])) else {
        return open;
    };

    let mut seen = BTreeSet::new();

    for line in out.stdout.split('\n') {
        let fields: Vec<&str> = line.split(PANES_SEPARATOR).collect();
        if fields.len() < PANES_COLUMNS || seen.contains(fields[0]) {
            continue;
        }

        seen.insert(fields[0].to_string());

        let Ok(pid) = fields[2].parse::<i64>() else {
            continue;
        };

        if let Some(first) = open.get_mut(fields[1]) {
            first.twins.push(fields[0].to_string());

            continue;
        }

        let mut pane = Pane {
            id: fields[0].to_string(),
            pid,
            dead: fields[3] == "dead",
            status: SIGNALLED,
            twins: Vec::new(),
            env: fields[5].to_string(),
        };

        if pane.dead
            && let Ok(status) = fields[4].parse::<i64>()
        {
            pane.status = status;
        }

        open.insert(fields[1].to_string(), pane);
    }

    open
}

fn uptimes(ctx: &dyn Context, pids: &[String]) -> BTreeMap<i64, i64> {
    let mut seconds = BTreeMap::new();

    let Ok(out) = ctx.sys().run(Command::new(&["ps", "-o", "pid=,etimes=", "-p", &pids.join(",")])) else {
        return seconds;
    };

    for line in out.stdout.split('\n') {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 2 {
            continue;
        }

        if let (Ok(pid), Ok(elapsed)) = (fields[0].parse::<i64>(), fields[1].parse::<i64>()) {
            seconds.insert(pid, elapsed);
        }
    }

    seconds
}

/// Every session's panes, by pid: an agent's idleness is measured on activity, since age says nothing of it.
pub fn activity(ctx: &dyn Context, options: &Options) -> BTreeMap<i64, OffsetDateTime> {
    let options = options.resolved();
    let mut moved = BTreeMap::new();

    let Ok(out) = ctx.sys().run(options.tmux(&["list-panes", "-a", "-F", "#{pane_pid} #{window_activity}"])) else {
        return moved;
    };

    for line in out.stdout.split('\n') {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 2 {
            continue;
        }

        if let (Ok(pid), Ok(at)) = (fields[0].parse::<i64>(), fields[1].parse::<i64>())
            && let Ok(at) = OffsetDateTime::from_unix_timestamp(at)
        {
            moved.insert(pid, at);
        }
    }

    moved
}

pub fn alive(ctx: &dyn Context, options: &Options) -> bool {
    let options = options.resolved();

    ctx.sys().run(options.tmux(&["has-session", "-t", &session_target(&options)])).is_ok()
}

pub fn ensure_session(ctx: &dyn Context, options: &Options, dir: &str) -> sys::Result<()> {
    if alive(ctx, options) {
        return Ok(());
    }

    let options = options.resolved();

    sys::exec(
        ctx,
        options.tmux(&["new-session", "-d", "-s", &options.session, "-n", "scratch", "-c", dir, "-x", BORN_WIDTH, "-y", BORN_HEIGHT]),
    )
    .map(|_| ())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Job {
    pub window: String,
    pub dir: String,
    pub cmd: String,
    /// NAME=value pairs.
    pub env: Vec<String>,
}

/// The command is the pane, so its exit leaves a corpse with a status; option and pipe ride the same call, so nothing slips in first.
pub fn start(ctx: &dyn Context, options: &Options, job: &Job) -> sys::Result<()> {
    let options = options.resolved();

    ensure_session(ctx, &options, &job.dir)?;

    if let Some(pane) = windows(ctx, &options).get(&job.window)
        && pane.dead
    {
        close(ctx, &options, pane)?;
    }

    // A fresh journal per run: the last shutdown's "exited with code 130" would otherwise read as a failure.
    let journal = options.log_path(&job.window);
    for path in [journal.clone(), format!("{journal}{ROTATED_SUFFIX}")] {
        file::remove(ctx, &path)?;
    }

    mark(ctx, &options, &job.window, &format!("{UP_MARKER}{} ===", gocompat::time::rfc3339(options.now())))?;

    let target = target(&options, &job.window);

    let mut args: Vec<String> =
        ["new-window", "-d", "-t", &session_target(&options), "-n", &job.window, "-c", &job.dir].map(str::to_string).to_vec();

    for pair in &job.env {
        args.extend(["-e".to_string(), pair.clone()]);
    }

    args.extend(["-e".to_string(), format!("{COMMAND_KEY}={}", job.cmd), format!("exec {} -lc \"${COMMAND_KEY}\"", user::SHELL)]);

    args.extend([";", "set-option", "-w", "-t", &target, "remain-on-exit", "on"].map(str::to_string));
    args.extend([";", "set-option", "-w", "-t", &target, ENV_OPTION, &fingerprint(&job.env)].map(str::to_string));
    args.extend([";", "pipe-pane", "-o", "-t", &target, &sink(&journal)].map(str::to_string));

    sys::exec(ctx, options.tmux(&args)).map(|_| ())
}

/// GNU split hands each chunk to a shell that rotates the journal first, so a process talking for days fills no disk.
fn sink(journal: &str) -> String {
    let limit = JOURNAL_BYTES.to_string();
    let rotate = format!(r#"if [ -e "$L" ] && [ "$(wc -c < "$L")" -ge {limit} ]; then mv "$L" "$L{ROTATED_SUFFIX}"; fi; cat >> "$L""#);

    format!(
        r#"export SHELL=/bin/sh L={}; exec split -b {limit} -a 9 -d --filter={} - "$L.chunk""#,
        sys::shell_quote(journal),
        sys::shell_quote(&rotate)
    )
}

pub fn stop(ctx: &dyn Context, options: &Options, window: &str) -> sys::Result<()> {
    let options = options.resolved();

    mark(ctx, &options, window, &format!("{DOWN_MARKER}{} ===", gocompat::time::rfc3339(options.now())))?;

    let Some(pane) = windows(ctx, &options).remove(window) else {
        return sys::exec(ctx, options.tmux(&["kill-window", "-t", &target(&options, window)])).map(|_| ());
    };

    if !pane.dead {
        sys::exec(ctx, options.tmux(&["send-keys", "-t", &pane.id, "C-c"]))?;

        if !options.grace.is_zero() {
            std::thread::sleep(options.grace);
        }
    }

    close(ctx, &options, &pane)
}

fn close(ctx: &dyn Context, options: &Options, pane: &Pane) -> sys::Result<()> {
    for id in pane.windows() {
        sys::exec(ctx, options.tmux(&["kill-window", "-t", &id]))?;
    }

    Ok(())
}

pub fn logs(ctx: &dyn Context, options: &Options, window: &str, lines: usize) -> Result<Vec<String>, protocol::Error> {
    let options = options.resolved();
    let lines = if lines == 0 { DEFAULT_LINES } else { lines };

    let Ok(raw) = file::tail(ctx, &options.log_path(window), TAIL_BYTES as i64) else {
        return Err(protocol::Error::new(ErrorCode::ProjectNotFound, t!("tmux.journal.none", window)).with_fix(t!("tmux.journal.none.fix")));
    };

    Ok(tail(&raw, lines))
}

/// Only the journal since the last start marker counts.
pub fn failed(ctx: &dyn Context, options: &Options, window: &str) -> bool {
    let Ok(raw) = file::tail(ctx, &options.log_path(window), TAIL_BYTES as i64) else {
        return false;
    };

    let text = gocompat::utf8::lossy(&raw);
    let since = text.rfind(UP_MARKER).map_or(&*text, |at| &text[at..]);

    FATAL.is_match(since)
}

pub fn state(ctx: &dyn Context, options: &Options, window: &str, pkgmgr: &str, port: i64, collected: &Collection) -> ProcessState {
    let up = collected.port_up(port);

    // A service row is systemd's: down means its port is silent, whereas stopped would say we stopped it.
    if pkgmgr == "service" {
        return if up { ProcessState::Service } else { ProcessState::Down };
    }

    // Zero is a stop; any other status, or a signal, is a failure.
    if let Some(status) = collected.exited(window) {
        return if status == 0 { ProcessState::Stopped } else { ProcessState::Failed };
    }

    if !collected.running(window) {
        // Started some other way: project.down has no grip on it.
        return if up { ProcessState::External } else { ProcessState::Stopped };
    }

    if up {
        return ProcessState::Online;
    }

    if failed(ctx, options, window) {
        return ProcessState::Failed;
    }

    ProcessState::Starting
}

fn mark(ctx: &dyn Context, options: &Options, window: &str, line: &str) -> sys::Result<()> {
    let log_path = options.log_path(window);
    let folder = log_path.rsplit_once('/').map_or("", |(folder, _)| folder);

    file::mkdir_owned(ctx, folder, &options.user, &options.user, 0o755)?;

    file::append(ctx, &log_path, format!("\n{line}\n").as_bytes(), &options.user)
}

/// A tail cut mid-line starts on the first whole line after the cut.
fn tail(raw: &[u8], lines: usize) -> Vec<String> {
    let mut text = raw;

    if text.len() >= TAIL_BYTES
        && let Some(cut) = text.iter().position(|byte| *byte == b'\n')
    {
        text = &text[cut + 1..];
    }

    let end = text.iter().rposition(|byte| *byte != b'\n').map_or(0, |at| at + 1);
    let all: Vec<&[u8]> = text[..end].split(|byte| *byte == b'\n').collect();

    if all.len() == 1 && all[0].is_empty() {
        return Vec::new();
    }

    let start = all.len().saturating_sub(lines);

    all[start..].iter().map(|line| gocompat::utf8::lossy(line).into_owned()).collect()
}

/// Exact on both sides, or a window the user opened under a longer name with the same prefix would answer.
pub fn target(options: &Options, window: &str) -> String {
    format!("{}:={window}", session_target(options))
}

fn session_target(options: &Options) -> String {
    format!("={}", options.resolved().session)
}

pub fn running(ctx: &dyn Context, options: &Options, window: &str) -> bool {
    Collection { windows: windows(ctx, &options.resolved()), ..Collection::default() }.running(window)
}

pub fn open(ctx: &dyn Context, options: &Options, window: &str) -> bool {
    windows(ctx, &options.resolved()).contains_key(window)
}

/// What a gesture on a window refuses with: the protocol's own refusal, or the machine's failure under it.
#[derive(Debug)]
pub enum Error {
    Refused(protocol::Error),
    Sys(sys::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Refused(refusal) => refusal.fmt(f),
            Error::Sys(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<sys::Error> for Error {
    fn from(error: sys::Error) -> Error {
        Error::Sys(error)
    }
}

impl From<protocol::Error> for Error {
    fn from(refusal: protocol::Error) -> Error {
        Error::Refused(refusal)
    }
}

#[cfg(test)]
mod tests;
