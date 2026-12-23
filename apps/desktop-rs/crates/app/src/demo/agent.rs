use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use contract::{
    HelloResult, License, Machine, Pkgmgr, Process, ProcessState, Project, ProjectBranchesResult,
    ProjectGitStatusResult, ProjectState, SnapshotResult,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::areas::{self, Demo};
use super::events::{Channel, Silent};
use super::logs::{Dice, failure, seed_of, startup, steady};
use super::{RECORDINGS, now_ms};

/// A start reads `starting` this long before its port answers.
const STARTUP_MS: u64 = 2500;
const TICK: Duration = Duration::from_millis(40);
const LONG_HISTORY: usize = 20_000;
const SHORT_HISTORY: usize = 400;

#[derive(Deserialize)]
pub(crate) struct Recording {
    pub snapshot: SnapshotResult,
    pub git: HashMap<String, ProjectGitStatusResult>,
}

pub(crate) fn recording(server: &str) -> Option<Recording> {
    let (_, text) = RECORDINGS.iter().find(|(id, _)| *id == server)?;

    serde_json::from_str(text).ok()
}

/// A server added during the demo: a fresh Ubuntu machine, nothing installed, its agent the app's own version.
fn fresh_recording(server: &str) -> Recording {
    let fresh = json!({
        "snapshot": {
            "machine": {
                "hostname": server,
                "os": "ubuntu",
                "version": "24.04",
                "arch": "amd64",
                "cores": 2,
                "uptime_s": 120,
                "load": [0.02, 0.01, 0.0],
                "ram_total_mb": 4096,
                "ram_used_mb": 412,
                "swap_mb": 0,
                "disk_total_gb": 80,
                "disk_free_gb": 74,
                "agent_version": env!("CARGO_PKG_VERSION"),
            },
            "services": [],
            "projects": [],
            "sessions": [],
            "license": "valid",
        },
        "git": {},
    });

    serde_json::from_value(fresh).unwrap_or_else(|error| panic!("the fresh recording: {error}"))
}

/// The machine a few seconds later than its recording: two slow waves and a little noise, the same for every channel.
fn living(machine: &mut Machine, now: u64) {
    let beat = now / 3000;
    let seconds = beat as f64 * 3.;
    let noise = Dice::new(beat).next(1000) as f64 / 1000. - 0.5;
    let wave = (seconds / 47.).sin() * 0.7 + (seconds / 13.).sin() * 0.3;

    machine.ram_used_mb = (machine.ram_used_mb as f64 * (1. + 0.09 * wave + 0.01 * noise)) as u64;

    if let Some(recorded) = machine.cpu_percent {
        let share = (recorded * (1. + 0.7 * wave + 0.5 * noise)).clamp(0., 100.);

        machine.cpu_percent = Some((share * 10.).round() / 10.);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Run {
    Up(u64),
    Down(u64),
}

/// What the gestures changed, on disk, so the beat and the follow see what the control channel did.
struct Live {
    folder: PathBuf,
    epoch: u64,
}

impl Live {
    fn new(state: &Path, server: &str) -> Self {
        let folder = state.join(server);
        let epoch = std::fs::read_to_string(state.join("epoch"))
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or_else(now_ms);

        let _ = std::fs::create_dir_all(&folder);

        Self { folder, epoch }
    }

    fn file(&self, project: &str, process: &str) -> PathBuf {
        self.folder.join(format!("{project}__{process}"))
    }

    fn run(&self, project: &str, process: &str) -> Option<Run> {
        let text = std::fs::read_to_string(self.file(project, process)).ok()?;
        let (kind, at) = text.trim().split_once(' ')?;
        let at = at.parse().ok()?;

        match kind {
            "up" => Some(Run::Up(at)),
            "down" => Some(Run::Down(at)),
            _ => None,
        }
    }

    fn set(&self, project: &str, process: &str, run: Run) {
        let text = match run {
            Run::Up(at) => format!("up {at}"),
            Run::Down(at) => format!("down {at}"),
        };

        let _ = std::fs::write(self.file(project, process), text);
    }

    fn pulled(&self, project: &str) -> bool {
        self.folder.join(format!("{project}__pulled")).exists()
    }

    fn pull(&self, project: &str) {
        let _ = std::fs::write(self.folder.join(format!("{project}__pulled")), "");
    }

    fn process(&self, project: &str, recorded: &Process, now: u64) -> Process {
        let mut process = recorded.clone();
        let since_epoch = now.saturating_sub(self.epoch) / 1000;

        match self.run(project, &recorded.id) {
            None => {
                process.uptime_s = process.uptime_s.map(|uptime| uptime + since_epoch);
            }
            Some(Run::Down(_)) => {
                process.state = ProcessState::Stopped;
                process.pid = None;
                process.ram_mb = None;
                process.uptime_s = None;
                process.env_changed = None;
            }
            Some(Run::Up(at)) => {
                let elapsed = now.saturating_sub(at);
                let fails = recorded.state == ProcessState::Failed;

                process.state = match (elapsed < STARTUP_MS, fails) {
                    (true, _) => ProcessState::Starting,
                    (false, true) => ProcessState::Failed,
                    (false, false) => ProcessState::Online,
                };
                process.env_changed = None;

                if process.state == ProcessState::Failed {
                    process.pid = None;
                    process.ram_mb = None;
                    process.uptime_s = None;
                } else {
                    process.pid = Some(40_000 + (seed_of(&recorded.id) % 20_000) as i64);
                    process.ram_mb = Some(recorded.ram_mb.unwrap_or(180));
                    process.uptime_s = Some(elapsed / 1000);
                }
            }
        }

        process
    }

    fn project(&self, recorded: &Project, now: u64) -> Project {
        let mut project = recorded.clone();

        project.processes = recorded
            .processes
            .iter()
            .map(|process| self.process(&recorded.name, process, now))
            .collect();
        project.state = derived(&project.processes);

        project
    }
}

/// From worst to best, as the agent decides it: failed, starting, online, partial, stopped.
fn derived(processes: &[Process]) -> ProjectState {
    let states: Vec<ProcessState> = processes.iter().map(|process| process.state).collect();
    let running = |state: &ProcessState| {
        matches!(
            state,
            ProcessState::Online | ProcessState::External | ProcessState::Service
        )
    };

    if states.is_empty() {
        ProjectState::Stopped
    } else if states.contains(&ProcessState::Failed) {
        ProjectState::Failed
    } else if states.contains(&ProcessState::Starting) {
        ProjectState::Starting
    } else if states.iter().all(running) {
        ProjectState::Online
    } else if states.iter().any(running) {
        ProjectState::Partial
    } else {
        ProjectState::Stopped
    }
}

fn stamp(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|moment| moment.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

fn clock(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|moment| moment.format("%H:%M:%S%.3f").to_string())
        .unwrap_or_default()
}

/// The journal as the agent would hand it over now: the recorded run, then what the gestures changed.
fn history(live: &Live, project: &str, recorded: &Process, now: u64) -> Vec<String> {
    let long = recorded.pkgmgr == Pkgmgr::Bun && project == "flyleaf-api";
    let count = if long { LONG_HISTORY } else { SHORT_HISTORY };
    let started = now.saturating_sub(recorded.uptime_s.unwrap_or(3600) * 1000);
    let mut dice = Dice::new(seed_of(&recorded.id));
    let mut lines = vec![format!("=== pupitre up {} ===", stamp(started))];

    lines.extend(startup(recorded.pkgmgr, &recorded.id, recorded.port));

    match recorded.state {
        ProcessState::Failed => lines.extend(failure(recorded.pkgmgr)),
        ProcessState::Stopped => {
            for step in 0..120u64 {
                lines.push(steady(
                    recorded.pkgmgr,
                    &mut dice,
                    &clock(started + step * 900),
                ));
            }

            lines.push(format!(
                "=== pupitre down {} ===",
                stamp(started + 120 * 900)
            ));
        }
        _ => {
            let span = now.saturating_sub(started).max(1);

            for step in 0..count as u64 {
                let at = started + span * step / count as u64;

                lines.push(steady(recorded.pkgmgr, &mut dice, &clock(at)));
            }
        }
    }

    match live.run(project, &recorded.id) {
        None => lines,
        Some(Run::Down(at)) => {
            lines.push(format!("=== pupitre down {} ===", stamp(at)));
            lines
        }
        Some(Run::Up(at)) => {
            let mut fresh = vec![format!("=== pupitre up {} ===", stamp(at))];

            fresh.extend(startup(recorded.pkgmgr, &recorded.id, recorded.port));

            if recorded.state == ProcessState::Failed {
                fresh.extend(failure(recorded.pkgmgr));
            }

            fresh
        }
    }
}

/// The journal a demo process starts with, for the screen tests that draw it without any channel.
#[cfg(test)]
pub(crate) fn recorded_history(server: &str, project: &str, process: &str) -> Vec<String> {
    let folder = std::env::temp_dir().join(format!("pupitre-history-{}", std::process::id()));
    let live = Live::new(&folder, server);
    let recorded = recording(server)
        .and_then(|recording| {
            recording
                .snapshot
                .projects
                .into_iter()
                .find(|held| held.name == project)
        })
        .and_then(|held| held.processes.into_iter().find(|held| held.id == process));

    let lines = recorded.map_or_else(Vec::new, |recorded| {
        history(&live, project, &recorded, now_ms())
    });

    let _ = std::fs::remove_dir_all(folder);
    lines
}

struct Agent {
    server: String,
    state: PathBuf,
    recording: Recording,
    live: Live,
    out: io::StdoutLock<'static>,
}

pub fn serve(server: &str, state: &Path) -> i32 {
    let recording = recording(server).unwrap_or_else(|| fresh_recording(server));

    if areas::link_down(state, server) {
        eprintln!("ssh: connect to host {server} port 22: Operation timed out");
        return 255;
    }

    let mut agent = Agent {
        server: server.to_owned(),
        state: state.to_path_buf(),
        recording,
        live: Live::new(state, server),
        out: io::stdout().lock(),
    };

    for line in io::stdin().lock().lines() {
        let Ok(line) = line else {
            break;
        };
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            continue;
        };

        // The secrets of an install follow its request on a line of their own.
        let Some(cmd) = request["cmd"].as_str().map(str::to_owned) else {
            continue;
        };

        if areas::rebooting(state, server) {
            break;
        }

        let id = request["id"].as_u64().unwrap_or_default();
        let params = request.get("params").cloned().unwrap_or(json!({}));

        if agent.answer(id, &cmd, &params).is_err() {
            break;
        }
    }

    0
}

impl Agent {
    fn say(&mut self, value: &Value) -> io::Result<()> {
        writeln!(self.out, "{value}")?;
        self.out.flush()
    }

    fn ok(&mut self, id: u64, result: Value) -> io::Result<()> {
        self.say(&json!({ "id": id, "ok": true, "result": result }))
    }

    fn refuse(&mut self, id: u64, code: &str, message: &str, fix: Option<&str>) -> io::Result<()> {
        let mut error = json!({ "code": code, "message": message });

        if let Some(fix) = fix {
            error["fix"] = json!(fix);
        }

        self.say(&json!({ "id": id, "ok": false, "error": error }))
    }

    fn log(&mut self, id: u64, line: &str) -> io::Result<()> {
        self.say(&json!({ "id": id, "event": "log", "line": line }))
    }

    /// The recording's projects as this run's gestures left them, the ones added in the demo among them.
    fn declared(&self) -> Vec<Project> {
        areas::declared(&self.state, &self.server, &self.recording.snapshot.projects)
    }

    fn projects(&self) -> Vec<Project> {
        let now = now_ms();

        self.declared()
            .iter()
            .map(|project| self.live.project(project, now))
            .collect()
    }

    fn recorded(&self, name: &str) -> Option<Project> {
        self.declared()
            .into_iter()
            .find(|project| project.name == name)
    }

    fn agent_version(&self) -> String {
        areas::agent_version(
            &self.state,
            &self.server,
            &self.recording.snapshot.machine.agent_version,
        )
    }

    fn answer(&mut self, id: u64, cmd: &str, params: &Value) -> io::Result<()> {
        let name = params["name"].as_str().unwrap_or_default().to_owned();
        let process = params["process"].as_str().map(str::to_owned);

        match cmd {
            "hello" => {
                let hello = HelloResult {
                    agent_version: self.agent_version(),
                    protocol: i64::from(contract::PROTOCOL_VERSION),
                    server_id: None,
                    license: License::Valid,
                    capabilities: Vec::new(),
                    config: None,
                };

                self.ok(id, json!(hello))
            }
            "ping" => self.ok(id, json!({ "ts": stamp(now_ms()) })),
            "snapshot" => {
                let mut snapshot = self.recording.snapshot.clone();

                snapshot.projects = self.projects();

                if let Some(uptime) = areas::uptime_since_reboot(&self.state, &self.server) {
                    snapshot.machine.uptime_s = uptime;
                }

                snapshot.machine.agent_version = self.agent_version();
                living(&mut snapshot.machine, now_ms());
                snapshot.services = areas::live_services(&Demo {
                    server: &self.server,
                    recording: &self.recording,
                    state: &self.state,
                    events: &Silent,
                });
                self.ok(id, json!(snapshot))
            }
            "project.up" | "project.restart" | "project.down" if name == "all" => {
                self.every(id, cmd != "project.down")
            }
            "project.list" => {
                let projects = self.projects();

                self.ok(id, json!({ "projects": projects }))
            }
            "project.up" | "project.restart" => self.start(id, &name, process.as_deref()),
            "project.down" => self.stop(id, &name, process.as_deref()),
            "project.git_status" => {
                sleep(Duration::from_millis(700));
                self.git(id, &name)
            }
            "project.branches" => self.branches(id, &name),
            "project.sync" => self.sync(id, &name),
            "project.logs" => self.logs(id, &name, process.as_deref(), params),
            "reboot" => {
                areas::reboot(&self.state, &self.server);
                self.ok(id, json!({}))
            }
            "install" => self.install(id, params),
            other => self.answer_from_areas(id, other, params),
        }
    }

    /// An error ends the process: the demo's cut, while the run it started goes on by the clock.
    fn install(&mut self, id: u64, params: &Value) -> io::Result<()> {
        let channel = Channel::new(id, &mut self.out);
        let demo = Demo {
            server: &self.server,
            recording: &self.recording,
            state: &self.state,
            events: &channel,
        };
        let answer = areas::install(&demo, params)?;

        match answer {
            Ok(result) => self.ok(id, result),
            Err(refused) => self.refuse(id, refused.code, &refused.message, refused.fix.as_deref()),
        }
    }

    fn answer_from_areas(&mut self, id: u64, cmd: &str, params: &Value) -> io::Result<()> {
        let channel = Channel::new(id, &mut self.out);
        let demo = Demo {
            server: &self.server,
            recording: &self.recording,
            state: &self.state,
            events: &channel,
        };
        let answer = areas::answer(&demo, cmd, params);

        if channel.is_broken() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }

        match answer {
            Some(Ok(result)) => self.ok(id, result),
            Some(Err(refused)) => {
                self.refuse(id, refused.code, &refused.message, refused.fix.as_deref())
            }
            None => self.refuse(
                id,
                "unknown_command",
                &format!("unknown command {cmd}"),
                None,
            ),
        }
    }

    /// "all" is the agent's own word: every declared project, a process held by another left as it is.
    fn every(&mut self, id: u64, up: bool) -> io::Result<()> {
        let now = now_ms();
        let run = if up { Run::Up(now) } else { Run::Down(now) };

        for project in &self.recording.snapshot.projects {
            for process in &project.processes {
                if process.pkgmgr != Pkgmgr::Service && (!up || process.held_by.is_none()) {
                    self.live.set(&project.name, &process.id, run);
                }
            }
        }

        let state = if up { "starting" } else { "stopped" };

        self.ok(id, json!({ "state": state }))
    }

    fn targets(&self, name: &str, process: Option<&str>) -> Option<Vec<Process>> {
        let project = self.recorded(name)?;

        Some(
            project
                .processes
                .into_iter()
                .filter(|held| process.is_none_or(|wanted| held.id == wanted))
                .filter(|held| held.pkgmgr != Pkgmgr::Service)
                .collect(),
        )
    }

    fn start(&mut self, id: u64, name: &str, process: Option<&str>) -> io::Result<()> {
        let Some(targets) = self.targets(name, process) else {
            return self.refuse(id, "project_not_found", &format!("no project {name}"), None);
        };

        if let Some(held) = targets.iter().find(|target| target.held_by.is_some()) {
            let holder = held.held_by.clone().unwrap_or_default();

            return self.refuse(
                id,
                "bad_request",
                &format!("port {} is held by {holder}", held.port),
                Some(&format!(
                    "Stop {holder}, or give {} another port, for example {}.",
                    held.id,
                    held.port + 20
                )),
            );
        }

        let now = now_ms();

        for target in &targets {
            self.live.set(name, &target.id, Run::Up(now));
        }

        self.ok(id, json!({ "state": "starting" }))
    }

    fn stop(&mut self, id: u64, name: &str, process: Option<&str>) -> io::Result<()> {
        let Some(targets) = self.targets(name, process) else {
            return self.refuse(id, "project_not_found", &format!("no project {name}"), None);
        };

        let now = now_ms();

        for target in &targets {
            self.live.set(name, &target.id, Run::Down(now));
        }

        sleep(Duration::from_millis(300));

        let state = self
            .projects()
            .into_iter()
            .find(|project| project.name == name)
            .map_or(ProjectState::Stopped, |project| project.state);

        self.ok(id, json!({ "state": state }))
    }

    fn git(&mut self, id: u64, name: &str) -> io::Result<()> {
        let Some(mut git) = self.recording.git.get(name).cloned() else {
            return self.refuse(id, "project_not_found", &format!("no project {name}"), None);
        };

        if self.live.pulled(name) {
            git.behind = 0;
        }

        self.ok(id, json!(git))
    }

    fn branches(&mut self, id: u64, name: &str) -> io::Result<()> {
        let Some(git) = self.recording.git.get(name).cloned() else {
            return self.refuse(id, "project_not_found", &format!("no project {name}"), None);
        };

        let branches = ProjectBranchesResult {
            repo: git.repo,
            root: git.root,
            current: git.current.clone(),
            dirty: git.dirty,
            local: if git.repo {
                vec![git.current]
            } else {
                Vec::new()
            },
            remote: if git.upstream.is_empty() {
                Vec::new()
            } else {
                vec![git.upstream]
            },
        };

        self.ok(id, json!(branches))
    }

    fn sync(&mut self, id: u64, name: &str) -> io::Result<()> {
        let Some(project) = self.recorded(name) else {
            return self.refuse(id, "project_not_found", &format!("no project {name}"), None);
        };

        for line in [
            "From github.com:flyleaf/api",
            "Fast-forward",
            " 3 files changed, 41 insertions(+), 12 deletions(-)",
        ] {
            sleep(Duration::from_millis(400));
            self.log(id, line)?;
        }

        for process in &project.processes {
            if let Some(install) = &process.install {
                sleep(Duration::from_millis(500));
                self.log(id, &format!("$ {install}"))?;
            }
        }

        self.live.pull(name);

        let state = self
            .projects()
            .into_iter()
            .find(|held| held.name == name)
            .map_or(ProjectState::Stopped, |held| held.state);

        self.ok(
            id,
            json!({ "pulled": true, "installed": true, "state": state }),
        )
    }

    fn logs(
        &mut self,
        id: u64,
        name: &str,
        process: Option<&str>,
        params: &Value,
    ) -> io::Result<()> {
        let recorded = self.recorded(name).and_then(|project| {
            project
                .processes
                .into_iter()
                .find(|held| Some(held.id.as_str()) == process)
        });

        let Some(recorded) = recorded else {
            return self.refuse(
                id,
                "project_not_found",
                &format!("no process {process:?} in {name}"),
                None,
            );
        };

        let history = history(&self.live, name, &recorded, now_ms());
        let wanted = params["lines"]
            .as_u64()
            .map_or(history.len(), |lines| lines as usize);
        let tail = &history[history.len().saturating_sub(wanted)..];

        if params["follow"].as_bool() != Some(true) {
            return self.ok(id, json!({ "lines": tail }));
        }

        for line in tail {
            self.log(id, line)?;
        }

        self.follow(id, name, &recorded)
    }

    /// Never answers: a follow ends with its channel, as the agent's does.
    fn follow(&mut self, id: u64, name: &str, recorded: &Process) -> io::Result<()> {
        let mut seen = self.live.run(name, &recorded.id);
        let mut queue: VecDeque<String> = VecDeque::new();
        let mut dice = Dice::new(seed_of(&recorded.id) ^ now_ms());

        loop {
            sleep(TICK);

            let run = self.live.run(name, &recorded.id);

            if run != seen {
                queue.clear();

                match run {
                    Some(Run::Up(at)) => {
                        queue.push_back(format!("=== pupitre up {} ===", stamp(at)));
                        queue.extend(startup(recorded.pkgmgr, &recorded.id, recorded.port));

                        if recorded.state == ProcessState::Failed {
                            queue.extend(failure(recorded.pkgmgr));
                        }
                    }
                    Some(Run::Down(at)) => {
                        queue.push_back(format!("=== pupitre down {} ===", stamp(at)))
                    }
                    None => {}
                }

                seen = run;
            }

            if let Some(line) = queue.pop_front() {
                self.log(id, &line)?;
                continue;
            }

            let state = self.live.process(name, recorded, now_ms()).state;

            if state == ProcessState::Online && dice.next(100) < 60 {
                let line = steady(recorded.pkgmgr, &mut dice, &clock(now_ms()));

                self.log(id, &line)?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn a_server_added_in_the_demo_is_a_bare_machine_on_the_apps_agent() {
        let fresh = fresh_recording("srv-new");

        assert!(fresh.snapshot.projects.is_empty());
        assert!(fresh.snapshot.services.is_empty());
        assert_eq!(fresh.snapshot.machine.hostname, "srv-new");
        assert_eq!(
            fresh.snapshot.machine.agent_version,
            env!("CARGO_PKG_VERSION")
        );
    }

    #[test]
    fn every_recording_reads_as_the_contract_says() {
        for (server, _) in RECORDINGS {
            let recorded = recording(server).unwrap_or_else(|| panic!("{server} does not parse"));

            assert!(!recorded.snapshot.projects.is_empty());

            for project in &recorded.snapshot.projects {
                assert!(
                    recorded.git.contains_key(&project.name),
                    "{server}: no git for {}",
                    project.name
                );
            }
        }
    }

    #[test]
    fn a_project_reads_its_worst_process() {
        let recorded = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let intranet = &recorded.snapshot.projects[1];
        let mut processes = intranet.processes.clone();

        assert_eq!(derived(&processes), ProjectState::Online);

        processes[1].state = ProcessState::Stopped;
        assert_eq!(derived(&processes), ProjectState::Partial);

        processes[0].state = ProcessState::Starting;
        assert_eq!(derived(&processes), ProjectState::Starting);
    }

    #[test]
    fn the_demo_machine_moves_and_stays_within_itself() {
        let recorded = recording("demo-atelier")
            .unwrap_or_else(|| panic!("no recording"))
            .snapshot
            .machine;
        let shares: HashSet<String> = (0..200)
            .map(|beat| {
                let mut machine = recorded.clone();
                living(&mut machine, beat * 3000);

                assert!(machine.ram_used_mb < machine.ram_total_mb);
                format!("{:?}", machine.cpu_percent)
            })
            .collect();

        assert!(shares.len() > 50, "{} figures", shares.len());
    }

    #[test]
    fn a_start_reads_starting_then_online() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let live = Live::new(folder.path(), "demo-atelier");
        let recorded = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let stopped = &recorded.snapshot.projects[3].processes[0];

        live.set("vite-starter", &stopped.id, Run::Up(1_000));

        assert_eq!(
            live.process("vite-starter", stopped, 1_500).state,
            ProcessState::Starting
        );
        assert_eq!(
            live.process("vite-starter", stopped, 9_000).state,
            ProcessState::Online
        );

        live.set("vite-starter", &stopped.id, Run::Down(10_000));

        assert_eq!(
            live.process("vite-starter", stopped, 11_000).state,
            ProcessState::Stopped
        );
    }
}
