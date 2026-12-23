use std::collections::{BTreeMap, VecDeque};
use std::sync::{LazyLock, Mutex};

use contract::{ErrorCode, Session};
use i18n::t;
use regex::Regex;
use sys::Command;
use time::{Duration, OffsetDateTime};

use crate::{Reader, Result, bad};

/// An abandoned JetBrains backend or agent holds memory for nobody.
pub const SESSION_IDLE: Duration = Duration::minutes(120);

pub const KILL_GRACE: Duration = Duration::seconds(2);

/// What the interruption and the closed window leave a dev server to end by itself, before any signal of ours.
const CLOSE_GRACE: Duration = Duration::milliseconds(500);

/// A container client stops its containers in the ten seconds Docker gives them; killed earlier, it leaves them running on their ports.
const CONTAINER_GRACE: Duration = Duration::seconds(12);

const DEATH_POLL: Duration = Duration::milliseconds(50);

/// A supervisor may start a child again between two passes; past these, what resists is said and left.
const KILL_PASSES: usize = 3;

const TOP_PROCESSES: usize = 12;
const MAX_ANCESTORS: usize = 40;

/// What one table may read from /proc; the rest waits for the next, the cache keeping the work of the ones before.
const MAX_ENVIRON_READS: usize = 32;

/// The window a detached process's environment names, empty for none, kept while its pid keeps its start.
#[derive(Clone, Debug)]
pub(crate) struct Marker {
    start: i64,
    window: String,
}

pub(crate) type Markers = Mutex<BTreeMap<i64, Marker>>;

/// A process a stop terminates, with the start that tells it from a later one under the same pid.
#[derive(Clone, Debug)]
pub(crate) struct Doomed {
    pid: i64,
    user: String,
    start: i64,
    program: String,
}

const SIGTERM: i32 = 15;
const SIGKILL: i32 = 9;

static REMOTE_IDE: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must("RemoteDev|remote-dev-server"));

/// Killing one of these would cut the channel the order arrived through.
const CARRIERS: [&str; 10] = ["tmux", "tmux-server", "sshd", "systemd", "init", "zsh", "bash", "sh", "login", "pupitred"];

const SHELLS: [&str; 3] = ["zsh", "bash", "sh"];

const CONTAINER_CLIENTS: [&str; 3] = ["docker", "docker-compose", "podman"];

#[derive(Clone, Debug, Default)]
pub(crate) struct Process {
    pub pid: i64,
    pub user: String,
    pub cpu: f64,
    pub ram_mb: i64,
    pub seconds: i64,
    pub args: String,
}

impl Process {
    fn program(&self) -> String {
        base(&field(&self.args, 0)).to_string()
    }

    /// A zombie holds neither memory nor port: it only waits for its parent to read its end.
    fn ended(&self) -> bool {
        self.args.ends_with("<defunct>")
    }
}

#[derive(Default)]
pub(crate) struct ProcessTable {
    pub rows: Vec<Process>,
    owner: BTreeMap<i64, i64>,
    /// Detached processes, by pid, and the window their inherited PUPITRE_PROJECT and PUPITRE_PROCESS name.
    adopted: BTreeMap<i64, String>,
}

impl ProcessTable {
    fn get(&self, pid: i64) -> Option<&Process> {
        self.rows.iter().find(|row| row.pid == pid)
    }

    pub(crate) fn program(&self, pid: i64) -> Option<String> {
        self.get(pid).map(Process::program)
    }

    /// The pane above a process; failing one, the nearest ancestor whose environment names a window that is open.
    pub(crate) fn window(&self, mut pid: i64, panes: &BTreeMap<i64, String>) -> String {
        for _ in 0..MAX_ANCESTORS {
            if let Some(name) = panes.get(&pid) {
                return name.clone();
            }

            if let Some(name) = self.adopted.get(&pid) {
                return if panes.values().any(|open| open == name) { name.clone() } else { String::new() };
            }

            match self.owner.get(&pid) {
                Some(&parent) if parent > 1 => pid = parent,
                _ => return String::new(),
            }
        }

        String::new()
    }

    fn ancestor(&self, pid: i64, mut of: i64) -> bool {
        for _ in 0..MAX_ANCESTORS {
            if pid == of {
                return true;
            }

            match self.owner.get(&of) {
                Some(&parent) if parent > 1 => of = parent,
                _ => return false,
            }
        }

        false
    }

    fn pane(&self, mut pid: i64, activity: &BTreeMap<i64, OffsetDateTime>) -> Option<OffsetDateTime> {
        for _ in 0..MAX_ANCESTORS {
            if let Some(at) = activity.get(&pid) {
                return Some(*at);
            }

            match self.owner.get(&pid) {
                Some(&parent) if parent > 1 => pid = parent,
                _ => return None,
            }
        }

        None
    }

    /// The window a detached process was started from, open or not; None for one that descends from a pane.
    fn detached(&self, mut pid: i64, panes: &BTreeMap<i64, String>) -> Option<&String> {
        for _ in 0..MAX_ANCESTORS {
            if panes.contains_key(&pid) {
                return None;
            }

            if let Some(name) = self.adopted.get(&pid) {
                return Some(name);
            }

            match self.owner.get(&pid) {
                Some(&parent) if parent > 1 => pid = parent,
                _ => return None,
            }
        }

        None
    }

    fn project(&self, pid: i64, panes: &BTreeMap<i64, String>) -> String {
        let window = self.window(pid, panes);

        registry::split_window(&window).map(|(project, _)| project.to_string()).unwrap_or_default()
    }

    /// Descendants count: a dev server is a shell, a package manager and the runtime doing the work.
    pub(crate) fn ram(&self, panes: &BTreeMap<i64, String>) -> BTreeMap<String, i64> {
        let mut totals = BTreeMap::new();

        for row in &self.rows {
            let name = self.window(row.pid, panes);
            if !name.is_empty() {
                *totals.entry(name).or_insert(0) += row.ram_mb;
            }
        }

        totals
    }
}

impl Reader {
    pub(crate) fn processes(&self) -> ProcessTable {
        self.table(MAX_ENVIRON_READS)
    }

    fn table(&self, reads: usize) -> ProcessTable {
        let mut table = ProcessTable::default();

        let Ok(out) = self.ctx().sys().run(Command::new(&["ps", "-eo", "pid=,ppid=,user=,pcpu=,rss=,etimes=,args="])) else {
            return table;
        };

        for line in out.stdout.split('\n') {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 7 {
                continue;
            }

            let (Ok(pid), Ok(ppid)) = (fields[0].parse::<i64>(), fields[1].parse::<i64>()) else {
                continue;
            };

            table.rows.push(Process {
                pid,
                user: fields[2].to_string(),
                cpu: fields[3].parse().unwrap_or(0.0),
                ram_mb: fields[4].parse::<i64>().unwrap_or(0) / 1024,
                seconds: fields[5].parse().unwrap_or(0),
                args: fields[6..].join(" "),
            });
            table.owner.insert(pid, ppid);
        }

        self.adopt(&mut table, reads);

        table
    }

    /// A Gradle daemon detaches to init and its JVM follows it: only the environment the window gave them still says whose they are.
    fn adopt(&self, table: &mut ProcessTable, limit: usize) {
        let user = &self.options.tmux.user;
        let now = self.now().unix_timestamp();

        let mut children: BTreeMap<i64, Vec<&Process>> = BTreeMap::new();
        for row in &table.rows {
            children.entry(table.owner[&row.pid]).or_default().push(row);
        }

        let mut queue: VecDeque<&Process> =
            children.get(&1).into_iter().flatten().filter(|row| &row.user == user && row.program() != "tmux").copied().collect();

        let mut markers = self.markers.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        markers.retain(|pid, _| table.owner.contains_key(pid));

        let mut adopted = BTreeMap::new();
        let mut reads = 0;

        while let Some(row) = queue.pop_front() {
            let start = now - row.seconds;

            let known = markers.get(&row.pid).filter(|marker| (marker.start - start).abs() <= 1).map(|marker| marker.window.clone());
            let window = match known {
                Some(window) => window,
                None if reads < limit => {
                    reads += 1;

                    let window = self.marker(row.pid);
                    markers.insert(row.pid, Marker { start, window: window.clone() });

                    window
                }
                None => continue,
            };

            if !window.is_empty() {
                adopted.insert(row.pid, window);
            }

            queue.extend(children.get(&row.pid).into_iter().flatten().filter(|child| &child.user == user));
        }

        table.adopted = adopted;
    }

    /// The pane's tree, and what left it: read before the window closes, while the parents still tell whose they are.
    pub(crate) fn running_in(&self, window: &str) -> Vec<Doomed> {
        let table = self.table(usize::MAX);
        let panes = self.panes();
        let agent = self.self_pid();
        let pane = panes.iter().find(|(_, name)| name.as_str() == window).map(|(pid, _)| *pid);

        self.doomed(&table, |row| {
            pane.is_some_and(|pane| table.ancestor(pane, row.pid) && !table.ancestor(row.pid, agent))
                || self.left(&table, &panes, row, window)
        })
    }

    /// Read without the snapshot's cap, so no detached descendant is left out of the stop.
    fn detached_of(&self, window: &str) -> Vec<Doomed> {
        let table = self.table(usize::MAX);
        let panes = self.panes();

        self.doomed(&table, |row| self.left(&table, &panes, row, window))
    }

    /// A shell counts: one that restarts its server in a loop brings the port back as long as it lives.
    fn left(&self, table: &ProcessTable, panes: &BTreeMap<i64, String>, row: &Process, window: &str) -> bool {
        let program = row.program();
        let carrier = CARRIERS.contains(&program.as_str()) && !SHELLS.contains(&program.as_str());

        !carrier && table.detached(row.pid, panes).is_some_and(|name| name == window) && !table.ancestor(row.pid, self.self_pid())
    }

    fn doomed(&self, table: &ProcessTable, ours: impl Fn(&Process) -> bool) -> Vec<Doomed> {
        let now = self.now().unix_timestamp();
        let user = &self.options.tmux.user;

        table
            .rows
            .iter()
            .filter(|row| row.pid > 1 && &row.user == user && !row.ended())
            .filter(|row| ours(row))
            .map(|row| Doomed { pid: row.pid, user: row.user.clone(), start: now - row.seconds, program: row.program() })
            .collect()
    }

    /// TERM, the grace, then KILL to the survivors; a pid that no longer has the start it was captured with is never signalled.
    pub(crate) fn terminate(&self, window: &str, running: Vec<Doomed>) {
        let mut left = self.outlived(window, running, CLOSE_GRACE);
        if left.is_empty() {
            return;
        }

        self.ctx().log(&format!("{window}: stopping {}", named(&left)));
        self.signal_all(&left, SIGTERM);

        let contained = left.iter().any(|target| CONTAINER_CLIENTS.contains(&target.program.as_str()));
        left = self.outlived(window, left, if contained { CONTAINER_GRACE } else { KILL_GRACE });

        for _ in 0..KILL_PASSES {
            if left.is_empty() {
                return;
            }

            self.signal_all(&left, SIGKILL);
            left = self.outlived(window, left, CLOSE_GRACE);
        }

        if !left.is_empty() {
            self.ctx().log(&format!("{window}: still running after the kill: {}", named(&left)));
        }
    }

    /// Waits for the captured processes to die, at most the grace, and answers those left with the ones detached meanwhile.
    fn outlived(&self, window: &str, captured: Vec<Doomed>, grace: Duration) -> Vec<Doomed> {
        let mut waited = Duration::ZERO;
        let mut left: Vec<Doomed> = self.still(&captured).into_iter().cloned().collect();

        while !left.is_empty() && waited < grace {
            self.sleep(DEATH_POLL);
            waited += DEATH_POLL;

            left = self.still(&left).into_iter().cloned().collect();
        }

        for detached in self.detached_of(window) {
            if !captured.iter().any(|known| known.pid == detached.pid) {
                left.push(detached);
            }
        }

        left
    }

    fn signal_all(&self, targets: &[Doomed], signal: i32) {
        for target in self.still(targets) {
            let _ = self.signal(target.pid, &target.user, signal);
        }
    }

    fn still<'a>(&self, doomed: &'a [Doomed]) -> Vec<&'a Doomed> {
        let table = self.table(0);
        let now = self.now().unix_timestamp();

        doomed
            .iter()
            .filter(|target| {
                table
                    .get(target.pid)
                    .is_some_and(|row| row.user == target.user && !row.ended() && (now - row.seconds - target.start).abs() <= 1)
            })
            .collect()
    }

    fn marker(&self, pid: i64) -> String {
        let Ok(environ) = self.ctx().sys().read_file(&format!("/proc/{pid}/environ")) else {
            return String::new();
        };

        let mut project = "";
        let mut process = "";

        for entry in environ.split(|&byte| byte == 0) {
            let entry = std::str::from_utf8(entry).unwrap_or_default();

            if let Some(value) = entry.strip_prefix("PUPITRE_PROJECT=") {
                project = value;
            } else if let Some(value) = entry.strip_prefix("PUPITRE_PROCESS=") {
                process = value;
            } else if entry.starts_with("_PUPITRE_ENV_KEYS=") {
                // Only a terminal's prompt hook exports it: a window's `zsh -lc` never reads .zshrc, so this process was started by hand.
                return String::new();
            }
        }

        if project.is_empty() || process.is_empty() || project.contains('/') || process.contains('/') {
            return String::new();
        }

        registry::window(project, process)
    }

    pub fn sessions_list(&self) -> Vec<Session> {
        let table = self.processes();

        self.sessions(&table, &self.panes())
    }

    pub(crate) fn sessions(&self, table: &ProcessTable, panes: &BTreeMap<i64, String>) -> Vec<Session> {
        let mut sessions: Vec<Session> = table
            .rows
            .iter()
            .filter_map(|row| {
                session_kind(row).map(|kind| Session {
                    pid: row.pid,
                    seconds: row.seconds,
                    ram_mb: row.ram_mb,
                    kind: kind.to_string(),
                    project: table.project(row.pid, panes),
                    command: row.args.clone(),
                })
            })
            .collect();

        sessions.sort_by_key(|session| session.pid);

        sessions
    }

    /// Judged on pane activity, not age: an agent typed into a minute ago may have lived for hours; paneless ones by age.
    pub fn clean_sessions(&self) -> i64 {
        let table = self.processes();
        let panes = self.panes();
        let activity = tmux::activity(self.ctx(), &self.options.tmux);
        let now = self.now();
        let mut killed = 0;

        for session in self.sessions(&table, &panes) {
            let quiet = match table.pane(session.pid, &activity) {
                Some(at) => now - at,
                None => Duration::seconds(session.seconds),
            };

            if quiet < SESSION_IDLE {
                continue;
            }

            let owner = table.get(session.pid).map(|row| row.user.clone()).unwrap_or_default();
            if self.signal(session.pid, &owner, SIGTERM).is_ok() {
                killed += 1;
            }
        }

        killed
    }

    pub fn processes_list(&self) -> Vec<contract::Process> {
        let table = self.processes();
        let panes = self.panes();

        let mut rows = table.rows.clone();
        rows.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal));
        rows.truncate(TOP_PROCESSES);

        rows.iter()
            .map(|row| contract::Process {
                pid: row.pid,
                cpu: row.cpu,
                ram_mb: row.ram_mb,
                command: row.program(),
                project: table.project(row.pid, &panes),
            })
            .collect()
    }

    pub fn kill(&self, pid: i64, force: bool) -> Result<()> {
        if pid <= 1 {
            return Err(bad_pid(pid.to_string(), t!("state.pid.refused.fix")));
        }

        let table = self.processes();

        let Some(target) = table.get(pid) else {
            return Err(bad_pid(pid.to_string(), t!("state.pid.gone.fix")));
        };

        let owner = self.options.tmux.resolved().user;
        if target.user != owner {
            return Err(bad_pid(t!("state.pid.foreign", pid.to_string(), &target.user), t!("state.pid.foreign.fix", owner)));
        }

        let program = target.program();
        if CARRIERS.contains(&program.as_str()) {
            return Err(bad_pid(t!("state.pid.carrier", program), t!("state.pid.carrier.fix")));
        }

        if table.ancestor(pid, self.self_pid()) {
            return Err(bad_pid(t!("state.pid.ancestor", pid.to_string()), t!("state.pid.ancestor.fix")));
        }

        if self.signal(pid, &target.user, SIGTERM).is_err() {
            return Err(protocol::Error::new(ErrorCode::Internal, t!("state.process.kill.failed", pid.to_string()))
                .with_fix(t!("state.process.kill.failed.fix"))
                .into());
        }

        if force {
            self.sleep(KILL_GRACE);

            if self.ctx().sys().signal(pid as i32, &target.user, 0).is_ok() {
                return Ok(self.signal(pid, &target.user, SIGKILL)?);
            }
        }

        Ok(())
    }

    /// The owner seen in the table goes along, so a pid since recycled by another account is never signalled.
    fn signal(&self, pid: i64, owner: &str, signal: i32) -> sys::Result<()> {
        self.ctx().log(&format!("kill -{signal} {pid}"));

        self.ctx().sys().signal(pid as i32, owner, signal)
    }

    pub(crate) fn panes(&self) -> BTreeMap<i64, String> {
        tmux::live_windows(self.ctx(), &self.options.tmux).into_iter().map(|(name, pid)| (pid, name)).collect()
    }
}

fn named(targets: &[Doomed]) -> String {
    targets.iter().map(|target| format!("{} {}", target.program, target.pid)).collect::<Vec<_>>().join(", ")
}

fn session_kind(row: &Process) -> Option<&'static str> {
    let program = row.program();
    let args = &row.args;

    if REMOTE_IDE.is_match(args) {
        return Some("ide");
    }

    let kind = match program.as_str() {
        "claude" => "claude",
        _ if args.contains(".claude/remote") || args.contains("ccd-cli") => "claude",
        "codex" => "codex",
        "cursor-agent" => "cursor",
        _ if args.contains("cursor-agent/versions/") => "cursor",
        "opencode" => "opencode",
        "gemini" => "gemini",
        _ if args.contains("gemini-cli") => "gemini",
        "copilot" => "copilot",
        "hermes" => "hermes",
        _ => return None,
    };

    Some(kind)
}

fn bad_pid(message: String, fix: String) -> modules::Error {
    bad(t!("state.pid.refused", message), fix)
}

pub(crate) fn base(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

pub(crate) fn field(line: &str, index: usize) -> String {
    line.split_whitespace().nth(index).unwrap_or_default().to_string()
}
