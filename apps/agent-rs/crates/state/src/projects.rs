use std::collections::BTreeMap;

use contract::{ErrorCode, ProcessInstall, ProjectActionResult, ProjectAttach, ProjectDebug, ProjectState, ProjectStateEntry};
use gocompat::context::Context as Channel;
use gocompat::json::is_zero;
use i18n::t;
use registry::{Naming, Process, Project, RouteRequest, same_dir};
use serde::Serialize;
use sys::{Context, file, user};
use time::Duration;

use crate::holders::elsewhere;
use crate::hosts::sync_local_names;
use crate::{Reader, Result, bad, tmux_unwrapped, unwrapped};

pub const ALL: &str = "all";

const DEBUG_FLAG: &str = "-PdebugPort=";

/// Newline-less output cannot grow a root process without bound, nor one burst deliver megabytes in a single poll.
const FOLLOW_PARTIAL_LIMIT: usize = 64 << 10;
const FOLLOW_READ_LIMIT: usize = 1 << 20;

/// Steps after the row is written only warn: a retry would merely be told the project is already declared.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Declared {
    #[serde(flatten)]
    pub project: contract::Project,
    #[serde(skip_serializing_if = "is_zero")]
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessRequest {
    pub id: String,
    pub dir: String,
    pub pkgmgr: String,
    pub host: String,
    pub port: i64,
    pub port_span: i64,
    pub cmd: String,
    pub install: String,
    pub routes: Vec<RouteRequest>,
    pub protected: Option<bool>,
}

/// A None field is left unchanged; processes replaces the whole list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdatePatch {
    pub repo: Option<String>,
    pub dir: Option<String>,
    pub branch: Option<String>,
    pub boot: Option<bool>,
    pub runtimes: Option<BTreeMap<String, String>>,
    pub protected: Option<bool>,
    pub processes: Option<Vec<ProcessRequest>>,
    /// Renames every address of the project under the server's domain.
    pub naming: Option<Naming>,
}

impl Reader {
    pub fn list(&self) -> Vec<contract::Project> {
        self.projects()
    }

    pub fn declared_projects(&self) -> Result<Vec<contract::Project>> {
        self.declared()?;

        Ok(self.projects())
    }

    /// All the request can be judged on is judged before the row is written; later refusals of the machine become warnings.
    pub fn add(&self, mut project: Project, processes: &[ProcessRequest]) -> Result<Declared> {
        let ctx = self.ctx();

        project.processes = resolve_processes(&self.domain(), &project.affixes(&Naming::of_server(ctx)), processes)?;

        self.check_runtimes(&project.runtimes.clone().unwrap_or_default())?;
        self.room_for_clone(&project)?;
        self.room_for_folders(&project)?;

        let mut warnings = Vec::new();

        self.rewrite(|reg| {
            reg.add(ctx, project.clone()).map_err(unwrapped)?;
            self.warn(&mut warnings, "state.project.warning.hosts", sync_local_names(ctx, reg).map_err(Into::into));

            Ok(())
        })?;

        self.warn(&mut warnings, "state.project.warning.dir", self.make_folders(&project, &project.processes));
        self.warn(&mut warnings, "state.project.warning.pin", self.pin(&project));
        warnings.extend(self.held_ports(&project));

        self.answer(&project.name, warnings)
    }

    /// A repository brings its folders with the clone, and git refuses to clone into a folder already holding them.
    fn make_folders(&self, project: &Project, processes: &[Process]) -> Result<()> {
        if cloned(project) {
            return Ok(());
        }

        let owner = &self.options.tmux.user;
        let path = project.path(&self.projects_root());

        if project.processes.is_empty() {
            return Ok(file::mkdir_owned(self.ctx(), &path, owner, owner, 0o755)?);
        }

        for process in processes {
            file::mkdir_owned(self.ctx(), &process.path(&path), owner, owner, 0o755)?;
        }

        Ok(())
    }

    pub(crate) fn room_for_folders(&self, project: &Project) -> Result<()> {
        if cloned(project) {
            return Ok(());
        }

        let path = project.path(&self.projects_root());

        if project.processes.is_empty() && self.ctx().sys().stat(&path).is_ok() {
            return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.project.dir.file", &project.name, &path))
                .with_fix(t!("state.project.dir.file.fix"))
                .into());
        }

        for process in &project.processes {
            let dir = process.path(&path);
            if self.ctx().sys().stat(&dir).is_ok() {
                return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.project.dir.file", project.window(&process.id), &dir))
                    .with_fix(t!("state.project.dir.file.fix"))
                    .into());
            }
        }

        Ok(())
    }

    fn warn(&self, warnings: &mut Vec<String>, key: &str, result: Result<()>) {
        if let Err(error) = result {
            self.ctx().log(&error.to_string());
            warnings.push(t!(key, error.to_string()));
        }
    }

    fn answer(&self, name: &str, warnings: Vec<String>) -> Result<Declared> {
        Ok(Declared { project: self.one(name)?, warnings })
    }

    /// git clones only into a folder that is absent, empty, or already holding that very repository.
    pub(crate) fn room_for_clone(&self, project: &Project) -> Result<()> {
        if !cloned(project) {
            return Ok(());
        }

        let ctx = self.ctx();
        let root = project.root_path(&self.projects_root());
        if !file::exists(ctx, &root) {
            return Ok(());
        }

        if ctx.sys().exists(&format!("{root}/.git")).unwrap_or(false) {
            if let Some(held) = self.other_repository(project, &root) {
                return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.project.repo.other", &project.name, held))
                    .with_fix(t!("state.project.repo.other.fix", &root, &project.repo))
                    .into());
            }

            return Ok(());
        }

        match file::list(ctx, &root) {
            Ok(entries) if !entries.is_empty() => {
                Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.project.dir.busy", &project.name, &root))
                    .with_fix(t!("state.project.dir.busy.fix", &project.repo))
                    .into())
            }
            _ => Ok(()),
        }
    }

    /// Only a running process whose command or folder changed restarts; a route or a branch touches nothing that runs.
    pub fn update(&self, name: &str, patch: UpdatePatch) -> Result<Declared> {
        let moves = match &patch.dir {
            Some(dir) => !same_dir(dir, &self.project(name)?.dir),
            None => false,
        };

        if moves {
            return self.with_install_lock(|| self.update_unlocked(name, patch));
        }

        self.update_unlocked(name, patch)
    }

    fn update_unlocked(&self, name: &str, patch: UpdatePatch) -> Result<Declared> {
        let ctx = self.ctx();

        if let Some(repo) = patch.repo.as_deref().filter(|repo| !valid_repo(repo)) {
            return Err(bad(t!("state.repo.invalid", repo), t!("state.repo.invalid.fix")));
        }

        if let Some(runtimes) = &patch.runtimes {
            self.check_runtimes(runtimes)?;
        }

        let processes = match &patch.processes {
            Some(requests) => {
                // Under a naming patch the registry renames them all: affixes put on here would be taken for names.
                let naming = if patch.naming.is_some() { Naming::default() } else { self.project(name)?.affixes(&Naming::of_server(ctx)) };

                Some(resolve_processes(&self.domain(), &naming, requests)?)
            }
            None => None,
        };

        let change = registry::Patch {
            repo: patch.repo.clone(),
            dir: patch.dir.clone(),
            branch: patch.branch.clone(),
            boot: patch.boot,
            runtimes: patch.runtimes.clone(),
            protected: patch.protected,
            processes,
            naming: patch.naming.clone(),
        };

        let reg = self.declared()?;
        let planned = reg.patched(ctx, name, change.clone())?;
        let standing = self.project(name)?;
        let moves = !same_dir(&standing.dir, &planned.dir);

        let halted = if moves {
            self.room_for_move(&standing, &planned)?;

            self.halt(&standing)?
        } else {
            Vec::new()
        };

        let mut current = Project::default();
        let mut updated = Project::default();
        let mut warnings = Vec::new();

        let rewritten = self.rewrite(|reg| {
            current = reg.get(name).cloned().ok_or_else(|| registry::not_found(name))?;
            updated = reg.patched(ctx, name, change.clone())?;

            let carried = self.carry(&current, &updated)?;

            if let Err(error) = reg.update(ctx, name, change) {
                if carried {
                    self.carry_back(&current, &updated);
                }

                return Err(unwrapped(error));
            }

            self.warn(&mut warnings, "state.project.warning.hosts", sync_local_names(ctx, reg).map_err(Into::into));

            Ok(())
        });

        if let Err(error) = rewritten {
            self.wake(&standing, &halted);

            return Err(error);
        }

        if moves {
            self.warn(&mut warnings, "state.project.warning.worktrees", self.repair_worktrees(&current, &updated));
            self.warn(&mut warnings, "state.project.warning.trust", self.trust(&updated));

            let services: Vec<String> =
                updated.processes.iter().filter(|process| process.is_service()).map(|process| updated.window(&process.id)).collect();
            if !services.is_empty() {
                warnings.push(t!("state.project.warning.service", services.join(", "), updated.path(&self.projects_root())));
            }
        }

        if patch.processes.is_some() {
            self.warn(&mut warnings, "state.project.warning.dir", self.make_folders(&updated, &added(&current, &updated)));
            warnings.extend(self.held_ports(&updated));
        }

        if patch.runtimes.is_some() {
            self.warn(&mut warnings, "state.project.warning.pin", self.pin(&updated));
        }

        if updated.repo != current.repo {
            self.warn(&mut warnings, "state.project.warning.origin", self.point_origin(&updated));
        }

        for was in &current.processes {
            let now = updated.process(&was.id);
            if !moves && now.is_some_and(|now| now.cmd == was.cmd && now.dir == was.dir) {
                continue;
            }

            let window = current.window(&was.id);
            let ran = halted.contains(&was.id) || tmux::running(ctx, &self.options.tmux, &window);

            // A pane whose command died is still a window, and a removed process is still on the record: both go.
            if (now.is_none() || tmux::open(ctx, &self.options.tmux, &window))
                && let Err(error) = self.stop(&current, was)
            {
                warnings.push(t!("state.project.warning.stop", &window, error.to_string()));

                continue;
            }

            if let Some(now) = now.filter(|_| ran)
                && let Err(error) = self.start(&updated, now)
            {
                let left = if moves { "state.project.warning.restart" } else { "state.project.warning.start" };
                warnings.push(t!(left, &window, error.to_string()));
            }
        }

        self.answer(name, warnings)
    }

    /// Removable is checked before anything is stopped: the refusal is the whole answer.
    pub fn remove(&self, name: &str) -> Result<Declared> {
        let ctx = self.ctx();

        let reg = self.declared()?;
        reg.removable(name)?;

        let mut warnings = Vec::new();

        if let Some(project) = reg.get(name) {
            for process in &project.processes {
                self.stop(project, process)?;
            }

            warnings = self.still_taken(project);
        }

        let mut removed = Project::default();

        self.rewrite(|reg| {
            removed = reg.remove(ctx, name).map_err(unwrapped)?;

            Ok(sync_local_names(ctx, &self.registry())?)
        })?;

        Ok(Declared { project: removed.contract(&self.projects_root()), warnings })
    }

    pub fn up(&self, target: &str, process: &str) -> Result<ProjectActionResult> {
        self.act(target, process, &|project, process| self.start(project, process))
    }

    pub fn down(&self, target: &str, process: &str) -> Result<ProjectActionResult> {
        self.act(target, process, &|project, process| self.stop(project, process))
    }

    pub fn restart(&self, target: &str, process: &str) -> Result<ProjectActionResult> {
        self.act(target, process, &|project, process| {
            self.stop(project, process)?;

            self.start(project, process)
        })
    }

    pub(crate) fn start(&self, project: &Project, process: &Process) -> Result<()> {
        self.start_with(project, process, &process.cmd)
    }

    fn start_with(&self, project: &Project, process: &Process, command: &str) -> Result<()> {
        let ctx = self.ctx();
        let window = project.window(&process.id);

        if tmux::running(ctx, &self.options.tmux, &window) {
            return Ok(());
        }

        let holder = elsewhere(&self.live_holders(&[process.port]), process.port, &window);
        if !holder.is_empty() {
            return Err(self.port_held(&window, process.port, &holder));
        }

        let dir = process.path(&project.path(&self.projects_root()));
        if !file::exists(ctx, &dir) {
            return Err(dir_missing(&window, &dir, &project.name));
        }

        let job = tmux::Job { window: window.clone(), dir, cmd: command.to_string(), env: self.process_environment(project, process) };
        tmux::start(ctx, &self.options.tmux, &job)?;

        self.note(&window, true)
    }

    pub(crate) fn declared(&self) -> Result<registry::File> {
        let reg = self.registry();
        if let Some(problem) = reg.problem() {
            return Err(problem.clone().into());
        }

        Ok(reg)
    }

    /// Under the cross-session lock, so a project.add and a domain move on two channels never overwrite each other.
    pub(crate) fn rewrite(&self, change: impl FnOnce(&mut registry::File) -> Result<()>) -> Result<()> {
        let _held = self.hold()?;

        let mut reg = self.declared()?;
        change(&mut reg)?;

        self.heal_environment(&self.registry());

        Ok(())
    }

    /// A window whose command died is still a window: a stop closes it, so it does not read as a failure forever.
    /// It answers once what the window ran is dead, not once the window is closed: a next start binds the same port.
    pub(crate) fn stop(&self, project: &Project, process: &Process) -> Result<()> {
        let ctx = self.ctx();
        let window = project.window(&process.id);
        let running = self.running_in(&window);

        if tmux::open(ctx, &self.options.tmux, &window) {
            tmux::stop(ctx, &self.options.tmux, &window)?;
        }

        self.terminate(&window, running);

        self.note(&window, false)
    }

    /// A "service" process is systemd's: neither a project nor "all" starts or stops it.
    fn act(&self, target: &str, id: &str, apply: &dyn Fn(&Project, &Process) -> Result<()>) -> Result<ProjectActionResult> {
        let file = self.declared()?;

        if target != ALL {
            let project = file.get(target).ok_or_else(|| registry::not_found(target))?;

            let processes: Vec<&Process> = if id.is_empty() {
                project.processes.iter().collect()
            } else {
                vec![project.process(id).ok_or_else(|| process_not_found(target, id))?]
            };

            for process in processes.into_iter().filter(|process| !process.is_service()) {
                apply(project, process)?;
            }

            return Ok(ProjectActionResult { state: self.one(target)?.state, projects: Vec::new() });
        }

        for project in &file.projects {
            for process in project.processes.iter().filter(|process| !process.is_service()) {
                apply(project, process)?;
            }
        }

        Ok(self.summary())
    }

    fn summary(&self) -> ProjectActionResult {
        let mut result = ProjectActionResult { state: ProjectState::Stopped, projects: Vec::new() };

        for project in self.projects() {
            if matches!(project.state, ProjectState::Online | ProjectState::Starting | ProjectState::Partial) {
                result.state = ProjectState::Online;
            }

            result.projects.push(ProjectStateEntry { name: project.name, state: project.state });
        }

        result
    }

    pub(crate) fn one(&self, name: &str) -> Result<contract::Project> {
        self.projects().into_iter().find(|project| project.name == name).ok_or_else(|| registry::not_found(name).into())
    }

    fn window(&self, name: &str, id: &str) -> Result<(Project, Process)> {
        let project = self.project(name)?;
        let process = project.process(id).cloned().ok_or_else(|| process_not_found(name, id))?;

        Ok((project, process))
    }

    pub fn logs(&self, name: &str, id: &str, lines: i64) -> Result<Vec<String>> {
        let (project, _) = self.window(name, id)?;

        Ok(tmux::logs(self.ctx(), &self.options.tmux, &project.window(id), lines.max(0) as usize)?)
    }

    pub fn follow(&self, channel: &Channel, name: &str, id: &str, lines: i64, emit: &mut dyn FnMut(&str)) -> Result<()> {
        for line in self.logs(name, id, lines)? {
            emit(&line);
        }

        let ctx = self.ctx();
        let path = self.options.tmux.log_path(&registry::window(name, id));
        let mut seen = self.size(&path);
        let mut partial: Vec<u8> = Vec::new();
        let deadline = self.now() + self.options.follow.limit;

        while !channel.is_done() && self.now() < deadline {
            self.pause(channel, self.options.follow.interval);

            // A restart empties the journal; the follow outlives the process and starts over.
            if self.size(&path) < seen {
                seen = 0;
                partial.clear();
            }

            let mut raw = match file::from(ctx, &path, seen) {
                Ok(raw) if !raw.is_empty() => raw,
                _ => continue,
            };

            // Only a burst's end is kept: its start is hours old by the time the reader sees it.
            if raw.len() > FOLLOW_READ_LIMIT {
                let skipped = raw.len() - FOLLOW_READ_LIMIT;
                seen += skipped as i64;
                raw.drain(..skipped);
            }

            seen += raw.len() as i64;

            // A line travels once whole: a read may land mid-line, on a progress bar or a download counter.
            partial.extend_from_slice(&raw);
            let mut pieces: Vec<&[u8]> = partial.split(|byte| *byte == b'\n').collect();
            let rest = pieces.pop().unwrap_or_default().to_vec();

            for line in pieces {
                emit(&gocompat::utf8::lossy(line));
            }

            partial = rest;

            // A stretch this long without a newline leaves as it stands rather than grow until the deadline.
            if partial.len() > FOLLOW_PARTIAL_LIMIT {
                emit(&gocompat::utf8::lossy(&partial));
                partial.clear();
            }
        }

        Ok(())
    }

    fn size(&self, path: &str) -> i64 {
        self.ctx().sys().stat(path).map_or(0, |(size, _)| size)
    }

    fn pause(&self, channel: &Channel, delay: Duration) {
        match &self.options.follow.sleep {
            Some(sleep) => sleep(delay),
            None => {
                channel.wait(delay.unsigned_abs());
            }
        }
    }

    /// The lock ends with the session, so a retry after a cut finds it free rather than a twin still running.
    pub(crate) fn with_install_lock<T>(&self, body: impl FnOnce() -> Result<T>) -> Result<T> {
        let Some(_held) = sys::lock::acquire(&self.options.install_lock)? else {
            return Err(protocol::Error::new(ErrorCode::Busy, t!("state.project.busy")).with_fix(t!("state.project.busy.fix")).into());
        };

        body()
    }

    pub fn install(&self, channel: &Channel, name: &str, id: &str, emit: &mut dyn FnMut(&str)) -> Result<Vec<ProcessInstall>> {
        self.with_install_lock(|| self.install_unlocked(channel, name, id, emit))
    }

    pub(crate) fn install_unlocked(
        &self,
        channel: &Channel,
        name: &str,
        id: &str,
        emit: &mut dyn FnMut(&str),
    ) -> Result<Vec<ProcessInstall>> {
        let project = self.project(name)?;

        let processes: Vec<&Process> = if id.is_empty() {
            project.processes.iter().collect()
        } else {
            vec![project.process(id).ok_or_else(|| process_not_found(name, id))?]
        };

        let ctx = self.ctx();
        let path = project.path(&self.projects_root());
        let mut installed = Vec::new();

        for process in processes {
            let command = process.install_command();
            if command.is_empty() {
                continue;
            }

            let window = project.window(&process.id);
            let dir = process.path(&path);
            if !file::exists(ctx, &dir) {
                return Err(dir_missing(&window, &dir, name));
            }

            // How dependencies were installed should never be a guess.
            ctx.log(&format!("{window} : {command}"));

            // A shell honours the line's "&&" and variables; the line is one argv word and runs as dev, never root.
            if user::stream_in(channel, ctx, &self.options.tmux.user, &dir, emit, &["zsh", "-lc", &command]).is_err() {
                return Err(protocol::Error::new(ErrorCode::Internal, t!("state.project.install.failed", &window, &command))
                    .with_fix(t!("state.project.install.failed.fix"))
                    .into());
            }

            installed.push(ProcessInstall { process: process.id.clone(), command });
        }

        Ok(installed)
    }

    pub fn url(&self, name: &str) -> Result<String> {
        Ok(self.project(name)?.url())
    }

    pub(crate) fn project(&self, name: &str) -> Result<Project> {
        self.declared()?.get(name).cloned().ok_or_else(|| registry::not_found(name).into())
    }

    pub fn attach(&self, name: &str, id: &str) -> Result<ProjectAttach> {
        let (project, process) = self.window(name, id)?;

        let window = project.window(id);
        if process.is_service() {
            return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.debug.service", &window))
                .with_fix(t!("state.attach.service.fix"))
                .into());
        }

        let session = tmux::attach(self.ctx(), &self.options.tmux, &window).map_err(tmux_unwrapped)?;

        Ok(ProjectAttach { session })
    }

    /// The debug port is declared per window, not guessed: a gradle row is not necessarily a JVM server.
    pub fn debug(&self, name: &str, id: &str) -> Result<ProjectDebug> {
        let (project, process) = self.window(name, id)?;

        let window = project.window(id);
        if process.is_service() {
            return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.debug.service", &window))
                .with_fix(t!("state.debug.service.fix"))
                .into());
        }

        let Some(port) = self.debug_port(&window) else {
            return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.debug.undeclared", &window))
                .with_fix(t!("state.debug.undeclared.fix", sys::env::DEBUG_PORTS_KEY, &window))
                .into());
        };

        self.stop(&project, &process)?;
        self.start_with(&project, &process, &format!("{} {DEBUG_FLAG}{port}", process.cmd))?;

        let current = self.one(name)?;

        current
            .processes
            .unwrap_or_default()
            .into_iter()
            .find(|running| running.id == id)
            .map(|running| ProjectDebug { state: running.state, port: running.port, debug_port: port })
            .ok_or_else(|| process_not_found(name, id).into())
    }

    /// Format: "project/process:port project/process:port".
    fn debug_port(&self, window: &str) -> Option<i64> {
        let value = sys::env::get(self.ctx(), sys::env::DEBUG_PORTS_KEY).ok()?.unwrap_or_default();

        // systemd's EnvironmentFile needs a spaced value quoted, and env.Get returns it with its quotes.
        let (_, raw) = value
            .trim_matches(['"', '\''])
            .split_whitespace()
            .filter_map(|entry| entry.split_once(':'))
            .find(|(declared, _)| *declared == window)?;

        raw.parse::<i64>().ok().filter(|port| (1..=registry::LAST_PORT).contains(port))
    }
}

fn cloned(project: &Project) -> bool {
    !project.repo.is_empty() && project.repo != "-"
}

/// Anything git can clone from, never one of its options nor a placeholder.
fn valid_repo(repo: &str) -> bool {
    !repo.is_empty() && !repo.starts_with('-') && !repo.contains(char::is_whitespace)
}

fn resolve_processes(domain: &str, naming: &Naming, requests: &[ProcessRequest]) -> Result<Vec<Process>> {
    requests
        .iter()
        .map(|request| {
            Ok(Process {
                id: request.id.clone(),
                dir: request.dir.clone(),
                pkgmgr: request.pkgmgr.clone(),
                host: request.host.clone(),
                port: request.port,
                port_span: request.port_span,
                routes: registry::resolve_routes(domain, naming, &request.routes)?,
                cmd: request.cmd.clone(),
                install: request.install.clone(),
                protected: request.protected,
            })
        })
        .collect()
}

fn added(before: &Project, after: &Project) -> Vec<Process> {
    after.processes.iter().filter(|process| before.process(&process.id).is_none()).cloned().collect()
}

fn process_not_found(project: &str, id: &str) -> protocol::Error {
    protocol::Error::new(ErrorCode::ProjectNotFound, t!("state.process.unknown", id, project)).with_fix(t!("state.process.unknown.fix"))
}

fn dir_missing(window: &str, dir: &str, project: &str) -> modules::Error {
    protocol::Error::new(ErrorCode::ProjectNotFound, t!("state.project.dir.missing", window, dir))
        .with_fix(t!("state.project.sync.fix", project))
        .into()
}

/// dev writes the repository, so HEAD is read inside the projects root, never through a link leaving it.
pub(crate) fn head(ctx: &dyn Context, projects: &str, dir: &str) -> String {
    let Ok(raw) = ctx.sys().read_file_in(projects, &format!("{dir}/.git/HEAD")) else {
        return String::new();
    };

    let text = String::from_utf8_lossy(&raw).trim().to_string();
    if let Some(reference) = text.strip_prefix("ref: refs/heads/") {
        return reference.to_string();
    }

    text.get(..7).map_or(text.clone(), str::to_string)
}
