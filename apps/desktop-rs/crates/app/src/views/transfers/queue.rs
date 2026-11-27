use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use data::transfers::{Direction, Status, Tool, TransferKind, TransferStore, remote_relative};
use futures::StreamExt;
use gpui::{App, AppContext, Context, Entity, EventEmitter, Global, Task};
use sha2::{Digest, Sha256};

use crate::views::files::remote::{Shared, stat, work_root};
use crate::views::transfers::model::{Failure, Transfer};
use crate::views::transfers::process::{Output, Spawner, run};
use crate::views::transfers::tools::{
    Ends, MAX_ATTEMPTS, Reach, SLOTS, backoff, capable_rsync, is_network_exit, parse_progress,
    rsync_args, scp_args,
};

/// A finished transfer stays on the panel this long, then leaves by itself.
pub const LINGER: Duration = Duration::from_secs(6);
const POLL_EVERY: Duration = Duration::from_millis(500);
/// Progress is redrawn four times a second at most, as Electron's `PROGRESS_INTERVAL_MS`.
pub const PROGRESS_EVERY: Duration = Duration::from_millis(250);
const STDERR_LIMIT: usize = 2000;

/// An upload has landed: the folder it went into is worth reading again.
pub struct Landed {
    pub server: String,
    pub remote_path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Intent {
    Run,
    Pause,
    Cancel,
}

struct Held {
    intent: Intent,
    kill: Option<Box<dyn FnMut()>>,
    stderr: String,
    _work: Option<Task<()>>,
    _poll: Option<Task<()>>,
}

/// How to reach a server with the app's `ssh`; nothing for a server the configuration does not know.
pub type Resolve = Rc<dyn Fn(&str, &App) -> Option<Reach>>;

/// What the queue reaches outside itself: the processes, the agent, and how each server is reached.
pub struct Deps {
    pub spawner: Rc<dyn Spawner>,
    pub remote: Shared,
    pub resolve: Resolve,
    pub rsync_candidates: Vec<String>,
    pub store: Option<TransferStore>,
}

/// Electron's `transfers-run`: at most two at a time, retried on a dropped connection, kept paused across a quit.
pub struct Transfers {
    deps: Deps,
    pub transfers: Vec<Transfer>,
    pub problem: Option<Failure>,
    held: HashMap<String, Held>,
    lingering: HashMap<String, Task<()>>,
    redraw: Option<Task<()>>,
    local_rsync: Option<Option<String>>,
    remote_rsync: HashMap<String, bool>,
    counter: u64,
}

impl EventEmitter<Landed> for Transfers {}

struct Kept(Entity<Transfers>);

impl Global for Kept {}

pub fn rsync_candidates() -> Vec<String> {
    if cfg!(target_os = "macos") {
        ["rsync", "/opt/homebrew/bin/rsync", "/usr/local/bin/rsync"]
            .map(str::to_owned)
            .into()
    } else {
        vec!["rsync".to_owned()]
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn base_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn local_stat(path: &Path) -> Option<(TransferKind, u64)> {
    let meta = fs::metadata(path).ok()?;

    if meta.is_dir() {
        Some((TransferKind::Dir, 0))
    } else {
        meta.is_file().then_some((TransferKind::File, meta.len()))
    }
}

fn sha256_of(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut chunk = [0u8; 65_536];

    loop {
        let read = file.read(&mut chunk).ok()?;

        if read == 0 {
            break;
        }

        hasher.update(&chunk[..read]);
    }

    Some(
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

fn under(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

impl Transfers {
    /// Restores what a quit left, every one of them paused: nothing moves before the reader asks.
    pub fn new(mut deps: Deps, cx: &mut Context<Self>) -> Self {
        let kept = deps
            .store
            .as_mut()
            .and_then(|store| store.restore().ok())
            .unwrap_or_default();
        let transfers: Vec<Transfer> = kept.into_iter().map(Transfer::restored).collect();

        cx.on_app_quit(|this, _| {
            this.shutdown();
            async {}
        })
        .detach();

        Self {
            counter: transfers.len() as u64,
            deps,
            transfers,
            problem: None,
            held: HashMap::new(),
            lingering: HashMap::new(),
            redraw: None,
            local_rsync: None,
            remote_rsync: HashMap::new(),
        }
    }

    pub fn get(cx: &mut App, deps: impl FnOnce(&App) -> Deps) -> Entity<Self> {
        if let Some(kept) = cx.try_global::<Kept>() {
            return kept.0.clone();
        }

        let deps = deps(cx);
        let transfers = cx.new(|cx| Self::new(deps, cx));

        cx.set_global(Kept(transfers.clone()));
        transfers
    }

    pub fn moving(&self) -> usize {
        self.transfers.iter().filter(|one| !one.settled()).count()
    }

    fn find(&self, id: &str) -> Option<&Transfer> {
        self.transfers.iter().find(|one| one.id == id)
    }

    fn find_mut(&mut self, id: &str) -> Option<&mut Transfer> {
        self.transfers.iter_mut().find(|one| one.id == id)
    }

    fn persist(&mut self) {
        let kept: Vec<_> = self.transfers.iter().map(Transfer::stored).collect();

        if let Some(store) = self.deps.store.as_mut()
            && let Err(error) = store.persist(&kept)
        {
            log::warn!("transfers not written: {error}");
        }
    }

    fn next_id(&mut self) -> String {
        self.counter += 1;

        format!("t{}{}", radix36(self.counter), radix36(now_ms()))
    }

    fn fresh(
        &mut self,
        server: &str,
        direction: Direction,
        kind: TransferKind,
        remote_path: String,
        local_path: PathBuf,
        total: Option<u64>,
    ) -> Transfer {
        let name = Some(base_name(&local_path))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| {
                remote_path
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            });

        Transfer {
            id: self.next_id(),
            server: server.to_owned(),
            direction,
            kind,
            name,
            remote_path,
            local_path,
            tool: Tool::Rsync,
            status: Status::Queued,
            done: 0,
            total,
            rate: None,
            remaining: None,
            attempt: 0,
            error: None,
            started_at: now_ms(),
        }
    }

    fn enqueue(&mut self, transfer: Transfer, cx: &mut Context<Self>) {
        self.transfers.push(transfer);
        self.persist();
        self.pump(cx);
        cx.notify();
    }

    /// Only what a dialog or a drop designated is sent; each file or folder goes into `remote_dir`.
    pub fn upload(
        &mut self,
        server: &str,
        remote_dir: &str,
        local_paths: &[PathBuf],
        cx: &mut Context<Self>,
    ) -> usize {
        self.problem = None;

        match self.queued(server, remote_dir, local_paths, cx) {
            Ok(chosen) => {
                let count = chosen.len();

                for transfer in chosen {
                    self.enqueue(transfer, cx);
                }

                count
            }
            Err(failure) => {
                self.problem = Some(failure);
                cx.notify();
                0
            }
        }
    }

    fn queued(
        &mut self,
        server: &str,
        remote_dir: &str,
        local_paths: &[PathBuf],
        cx: &App,
    ) -> Result<Vec<Transfer>, Failure> {
        if (self.deps.resolve)(server, cx).is_none() {
            return Err(Failure::ServerUnknown);
        }

        let dir = remote_relative(remote_dir).ok_or(Failure::RemotePath)?;

        if local_paths.is_empty() {
            return Err(Failure::LocalPath);
        }

        let mut chosen = Vec::new();

        for path in local_paths {
            if !path.is_absolute() {
                return Err(Failure::LocalPath);
            }

            let (kind, size) = local_stat(path).ok_or_else(|| Failure::LocalMissing {
                name: base_name(path),
            })?;
            let total = (kind == TransferKind::File).then_some(size);
            let remote = under(&dir, &base_name(path));

            chosen.push(self.fresh(server, Direction::Upload, kind, remote, path.clone(), total));
        }

        Ok(chosen)
    }

    /// Into `local_path` when it is a folder, under the remote name; to that very file otherwise.
    pub fn download(
        &mut self,
        server: &str,
        remote_path: &str,
        local_path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        self.problem = None;

        let checked = if (self.deps.resolve)(server, cx).is_none() {
            Err(Failure::ServerUnknown)
        } else if !local_path.is_absolute() {
            Err(Failure::LocalPath)
        } else {
            remote_relative(remote_path)
                .filter(|path| !path.is_empty())
                .ok_or(Failure::RemotePath)
        };

        let path = match checked {
            Ok(path) => path,
            Err(failure) => {
                self.problem = Some(failure);
                cx.notify();
                return Task::ready(false);
            }
        };

        let remote = self.deps.remote.clone();
        let server = server.to_owned();

        cx.spawn(async move |this, cx| {
            let answer = stat(&remote, &server, &path, false).await;

            this.update(cx, |this, cx| {
                let seen = match answer {
                    Ok(seen) => seen,
                    Err(error) => {
                        this.problem = Some(Failure::Call(error));
                        cx.notify();
                        return false;
                    }
                };
                let name = path.rsplit('/').next().unwrap_or_default().to_owned();
                let kind = if seen.kind == contract::schema::FsStatResultKind::Dir {
                    TransferKind::Dir
                } else {
                    TransferKind::File
                };
                let target = if local_path.is_dir() {
                    local_path.join(&name)
                } else {
                    local_path
                };
                let total = (kind == TransferKind::File).then_some(seen.size_bytes);
                let transfer = this.fresh(&server, Direction::Download, kind, path, target, total);

                this.enqueue(transfer, cx);
                true
            })
            .unwrap_or(false)
        })
    }

    fn running(&self) -> usize {
        self.transfers
            .iter()
            .filter(|one| one.status == Status::Running)
            .count()
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        let waiting: Vec<String> = self
            .transfers
            .iter()
            .filter(|one| one.status == Status::Queued && !self.held.contains_key(&one.id))
            .map(|one| one.id.clone())
            .collect();

        for id in waiting {
            if self.running() >= SLOTS {
                return;
            }

            self.start(&id, cx);
        }
    }

    fn start(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(server) = self.find(id).map(|one| one.server.clone()) else {
            return;
        };

        let Some(reach) = (self.deps.resolve)(&server, cx) else {
            if let Some(transfer) = self.find_mut(id) {
                transfer.status = Status::Failed;
                transfer.error = Some(Failure::ServerUnknown);
            }

            self.persist();
            self.pump(cx);
            cx.notify();
            return;
        };

        if let Some(transfer) = self.find_mut(id) {
            transfer.attempt += 1;
            transfer.error = None;
            transfer.status = Status::Running;
        }

        let id = id.to_owned();
        let work = cx.spawn({
            let id = id.clone();
            async move |this, cx| {
                let chosen = Self::tool_for(&this, &server, &reach, cx).await;
                let remote = this.update(cx, |this, _| this.deps.remote.clone()).ok();
                let root = match (&chosen, remote) {
                    (Some(_), Some(remote)) => work_root(&remote, &server).await.ok(),
                    _ => None,
                };

                let _ = this.update(cx, |this, cx| this.launch(&id, chosen, root, reach, cx));
            }
        });

        self.held.insert(
            id,
            Held {
                intent: Intent::Run,
                kill: None,
                stderr: String::new(),
                _work: Some(work),
                _poll: None,
            },
        );
        cx.notify();
    }

    async fn tool_for(
        this: &gpui::WeakEntity<Self>,
        server: &str,
        reach: &Reach,
        cx: &mut gpui::AsyncApp,
    ) -> Option<(Tool, String)> {
        let (spawner, known_here, candidates) = this
            .update(cx, |this, _| {
                (
                    this.deps.spawner.clone(),
                    this.local_rsync.clone(),
                    this.deps.rsync_candidates.clone(),
                )
            })
            .ok()?;

        let here = match known_here {
            Some(known) => known,
            None => {
                let mut found = None;

                for candidate in candidates {
                    let answer = run(&*spawner, &candidate, &["--version".to_owned()]).await;

                    if answer.is_some_and(|ran| ran.code == Some(0) && capable_rsync(&ran.stdout)) {
                        found = Some(candidate);
                        break;
                    }
                }

                let _ = this.update(cx, |this, _| this.local_rsync = Some(found.clone()));
                found
            }
        };

        let Some(here) = here else {
            return Some((Tool::Scp, "scp".to_owned()));
        };

        let known_there = this
            .update(cx, |this, _| this.remote_rsync.get(server).copied())
            .ok()?;

        let there = match known_there {
            Some(known) => known,
            None => {
                let mut args = vec!["-o".to_owned(), "BatchMode=yes".to_owned()];

                args.extend(reach.args.iter().cloned());
                args.push("command -v rsync".to_owned());

                let answer = run(&*spawner, &reach.program, &args).await?;

                if is_network_exit(answer.code) {
                    return None;
                }

                let present = answer.code == Some(0);

                let _ = this.update(cx, |this, _| {
                    this.remote_rsync.insert(server.to_owned(), present);
                });
                present
            }
        };

        Some(if there {
            (Tool::Rsync, here)
        } else {
            (Tool::Scp, "scp".to_owned())
        })
    }

    fn launch(
        &mut self,
        id: &str,
        chosen: Option<(Tool, String)>,
        root: Option<String>,
        reach: Reach,
        cx: &mut Context<Self>,
    ) {
        if self.find(id).map(|one| one.status) != Some(Status::Running) {
            return;
        }

        let (Some((tool, command)), Some(root)) = (chosen.clone(), root) else {
            let code = if chosen.is_some() { 5 } else { 255 };

            if let (Some((tool, _)), Some(transfer)) = (&chosen, self.find_mut(id)) {
                transfer.tool = *tool;
            }

            self.settle(id, Some(code), cx);
            return;
        };

        let Some(transfer) = self.find_mut(id) else {
            return;
        };

        transfer.tool = tool;

        let remote_absolute = under(&root, &transfer.remote_path);
        let ends = Ends {
            direction: transfer.direction,
            kind: transfer.kind,
            local_path: &transfer.local_path,
        };
        let args = match tool {
            Tool::Rsync => rsync_args(&ends, &reach, &remote_absolute),
            Tool::Scp => scp_args(&ends, &reach, &remote_absolute),
        };
        let measured = tool == Tool::Scp && transfer.direction == Direction::Download;
        let local = transfer.local_path.clone();

        if transfer.direction == Direction::Download
            && let Some(parent) = local.parent()
        {
            let _ = fs::create_dir_all(parent);
        }

        let mut running = match self.deps.spawner.spawn(&command, &args) {
            Ok(running) => running,
            Err(_) => {
                self.settle(id, Some(127), cx);
                return;
            }
        };

        let owned = id.to_owned();
        let work = cx.spawn(async move |this, cx| {
            while let Some(output) = running.output.next().await {
                let exited = matches!(output, Output::Exit(_));
                let _ = this.update(cx, |this, cx| this.heard(&owned, output, cx));

                if exited {
                    break;
                }
            }
        });
        let poll = measured.then(|| self.measure(id, local, cx));

        if let Some(held) = self.held.get_mut(id) {
            held.kill = Some(running.kill);
            held._work = Some(work);
            held._poll = poll;
        }

        cx.notify();
    }

    /// `scp` reports no progress: a download is measured by the local file growing.
    fn measure(&self, id: &str, local: PathBuf, cx: &mut Context<Self>) -> Task<()> {
        let id = id.to_owned();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL_EVERY).await;

                let alive = this.update(cx, |this, cx| {
                    if let (Some((TransferKind::File, size)), Some(transfer)) =
                        (local_stat(&local), this.find_mut(&id))
                    {
                        transfer.done = size;
                        cx.notify();
                    }
                });

                if alive.is_err() {
                    return;
                }
            }
        })
    }

    fn heard(&mut self, id: &str, output: Output, cx: &mut Context<Self>) {
        match output {
            Output::Out(chunk) => self.progressed(id, &chunk, cx),
            Output::Err(chunk) => {
                if let Some(held) = self.held.get_mut(id) {
                    held.stderr.push_str(&chunk);

                    let cut = held.stderr.len().saturating_sub(STDERR_LIMIT);
                    let cut = (cut..held.stderr.len())
                        .find(|at| held.stderr.is_char_boundary(*at))
                        .unwrap_or(cut);

                    held.stderr.drain(..cut);
                }
            }
            Output::Exit(code) => self.settle(id, code, cx),
        }
    }

    fn progressed(&mut self, id: &str, chunk: &str, cx: &mut Context<Self>) {
        let Some(progress) = parse_progress(chunk) else {
            return;
        };

        let Some(transfer) = self
            .find_mut(id)
            .filter(|one| one.status == Status::Running)
        else {
            return;
        };

        transfer.total = transfer
            .total
            .or_else(|| (progress.percent > 0).then(|| progress.done * 100 / progress.percent));
        transfer.done = progress.done;
        transfer.rate = Some(progress.rate);
        transfer.remaining = Some(progress.remaining);

        if self.redraw.is_none() {
            self.redraw = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PROGRESS_EVERY).await;

                let _ = this.update(cx, |this, cx| {
                    this.redraw = None;
                    cx.notify();
                });
            }));
        }
    }

    fn settle(&mut self, id: &str, code: Option<i32>, cx: &mut Context<Self>) {
        let intent = self.held.remove(id).map_or(Intent::Run, |held| {
            log::info!(
                "transfer {id} exit {code:?}: {}",
                held.stderr.trim().lines().last().unwrap_or_default()
            );
            held.intent
        });

        let Some(transfer) = self.find_mut(id) else {
            return;
        };

        transfer.rate = None;
        transfer.remaining = None;

        match intent {
            Intent::Cancel => transfer.status = Status::Cancelled,
            Intent::Pause => transfer.status = Status::Paused,
            Intent::Run if code == Some(0) => {
                self.verify(id, cx);
                return;
            }
            Intent::Run if is_network_exit(code) && transfer.attempt < MAX_ATTEMPTS => {
                let attempt = transfer.attempt;

                transfer.error = Some(Failure::Retrying { attempt });
                transfer.status = Status::Queued;
                self.persist();
                self.retry_after(id, backoff(attempt), cx);
                cx.notify();
                return;
            }
            Intent::Run => {
                transfer.error = Some(failed_with(code, transfer));
                transfer.status = Status::Failed;
            }
        }

        self.persist();
        self.pump(cx);
        cx.notify();
    }

    fn retry_after(&mut self, id: &str, wait: Duration, cx: &mut Context<Self>) {
        let owned = id.to_owned();
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;

            let _ = this.update(cx, |this, cx| {
                this.held.remove(&owned);

                if this.find(&owned).map(|one| one.status) == Some(Status::Queued) {
                    this.pump(cx);
                }
            });
        });

        self.held.insert(
            id.to_owned(),
            Held {
                intent: Intent::Run,
                kill: None,
                stderr: String::new(),
                _work: Some(timer),
                _poll: None,
            },
        );
    }

    /// `scp` gives no check of its own: a file sent whole is compared with the server's digest.
    fn verify(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(transfer) = self.find(id) else {
            return;
        };

        if transfer.tool != Tool::Scp || transfer.kind != TransferKind::File {
            self.finish(id, None, cx);
            return;
        }

        let (server, remote_path, local, name) = (
            transfer.server.clone(),
            transfer.remote_path.clone(),
            transfer.local_path.clone(),
            transfer.name.clone(),
        );
        let remote = self.deps.remote.clone();
        let owned = id.to_owned();

        cx.spawn(async move |this, cx| {
            let problem = match stat(&remote, &server, &remote_path, true).await {
                Err(error) => Some(Failure::Call(error)),
                Ok(seen) => {
                    let here = local_stat(&local).map(|(_, size)| size);
                    let digest = sha256_of(&local);
                    let same = here == Some(seen.size_bytes)
                        && digest.is_some_and(|digest| Some(digest) == seen.sha256);

                    (!same).then_some(Failure::Mismatch { name })
                }
            };

            let _ = this.update(cx, |this, cx| this.finish(&owned, problem, cx));
        })
        .detach();
    }

    fn finish(&mut self, id: &str, problem: Option<Failure>, cx: &mut Context<Self>) {
        let Some(transfer) = self.find_mut(id) else {
            return;
        };

        let landed = match problem {
            Some(problem) => {
                transfer.error = Some(problem);
                transfer.status = Status::Failed;
                None
            }
            None => {
                transfer.done = transfer.total.unwrap_or(transfer.done);
                transfer.error = None;
                transfer.remaining = Some(0);
                transfer.status = Status::Done;
                (transfer.direction == Direction::Upload).then(|| Landed {
                    server: transfer.server.clone(),
                    remote_path: transfer.remote_path.clone(),
                })
            }
        };

        if transfer.status == Status::Done {
            self.linger(id, cx);
        }

        if let Some(landed) = landed {
            cx.emit(landed);
        }

        self.persist();
        self.pump(cx);
        cx.notify();
    }

    fn linger(&mut self, id: &str, cx: &mut Context<Self>) {
        let owned = id.to_owned();
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LINGER).await;

            let _ = this.update(cx, |this, cx| {
                this.lingering.remove(&owned);
                this.dismiss(&owned, cx);
            });
        });

        self.lingering.insert(id.to_owned(), timer);
    }

    fn stop(&mut self, id: &str, intent: Intent, cx: &mut Context<Self>) {
        if self.find(id).is_none_or(Transfer::settled) {
            return;
        }

        if let Some(held) = self.held.get_mut(id)
            && let Some(kill) = held.kill.as_mut()
        {
            held.intent = intent;
            kill();
            return;
        }

        self.held.remove(id);

        if let Some(transfer) = self.find_mut(id) {
            transfer.error = None;
            transfer.rate = None;
            transfer.remaining = None;
            transfer.status = match intent {
                Intent::Cancel => Status::Cancelled,
                Intent::Pause | Intent::Run => Status::Paused,
            };
        }

        self.persist();
        self.pump(cx);
        cx.notify();
    }

    pub fn pause(&mut self, id: &str, cx: &mut Context<Self>) {
        self.stop(id, Intent::Pause, cx);
    }

    pub fn cancel(&mut self, id: &str, cx: &mut Context<Self>) {
        self.stop(id, Intent::Cancel, cx);
    }

    pub fn resume(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(transfer) = self.find_mut(id).filter(|one| one.status == Status::Paused) else {
            return;
        };

        transfer.error = None;
        transfer.status = Status::Queued;
        self.persist();
        self.pump(cx);
        cx.notify();
    }

    /// Only a settled transfer leaves the list; a running one is cancelled first.
    pub fn dismiss(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.find(id).is_some_and(Transfer::settled) {
            return;
        }

        self.lingering.remove(id);
        self.transfers.retain(|one| one.id != id);
        cx.notify();
    }

    pub fn dismiss_problem(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
    }

    fn shutdown(&mut self) {
        for held in self.held.values_mut() {
            held.intent = Intent::Pause;

            if let Some(kill) = held.kill.as_mut() {
                kill();
            }
        }

        for transfer in &mut self.transfers {
            if transfer.status == Status::Running {
                transfer.status = Status::Paused;
            }
        }

        self.persist();
    }
}

fn failed_with(code: Option<i32>, transfer: &Transfer) -> Failure {
    let name = transfer.name.clone();

    match code {
        _ if is_network_exit(code) => Failure::Network,
        Some(11) => Failure::Io { name },
        Some(23 | 24) => Failure::Partial { name },
        _ => Failure::Failed {
            tool: transfer.tool,
            name,
            code,
        },
    }
}

fn radix36(mut value: u64) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

    if value == 0 {
        return "0".to_owned();
    }

    let mut out = Vec::new();

    while value > 0 {
        out.push(DIGITS[(value % 36) as usize]);
        value /= 36;
    }

    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}
