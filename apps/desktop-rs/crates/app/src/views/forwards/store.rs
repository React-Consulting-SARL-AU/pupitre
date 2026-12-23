use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use data::forwards::{ForwardMemory, KeptForward};
use gpui::{App, AppContext, Context, Entity, Global, Task};
use local_mcp::Approvals;
use system::{ForwardOptions, ForwardRefusal, LocalPorts, Supervisor, local_port_for};

use crate::i18n::{Strings, fill};
use crate::runtime::{Runtime, Source};
use crate::stores::servers::Servers;
use crate::views::forwards::ports::{Probe, Spawn, Steady, SystemPorts};

const TICK: Duration = Duration::from_millis(500);

/// Electron's `PortForward`: a port of a server reached on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortForward {
    pub id: String,
    pub server_id: String,
    pub remote_port: u16,
    pub local_port: u16,
    /// A module identifier, a `project/process`, or a bare port.
    pub label: String,
    /// The local port this forward took last time, when something else holds it now.
    pub moved_from: Option<u16>,
    pub kept: bool,
    pub reconnecting: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Opening {
    /// Imposed: a sign-in that calls back `localhost:54545` only works on 54545.
    pub local_port: Option<u16>,
    /// The server's own number when it is free here.
    pub prefer_remote: bool,
    pub keep: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    Port(ForwardRefusal),
    UnknownServer,
    Spawn(String),
}

impl Refused {
    /// The sentence and its fix, as a screen shows them.
    pub fn said(&self, strings: &Strings) -> (String, Option<String>) {
        let words = &strings.forwards;

        match self {
            Self::Port(ForwardRefusal::PortRange) => (
                words.refused_port_range.to_owned(),
                Some(words.refused_port_range_fix.to_owned()),
            ),
            Self::Port(ForwardRefusal::PortTaken(port)) => {
                let port = port.to_string();
                let named = [("port", port.as_str())];

                (
                    fill(words.refused_port_taken, &named),
                    Some(fill(words.refused_port_taken_fix, &named)),
                )
            }
            Self::Port(ForwardRefusal::NoPort) => (
                words.refused_port_none.to_owned(),
                Some(words.refused_port_none_fix.to_owned()),
            ),
            Self::UnknownServer => (
                strings.refusals.server_unknown.to_owned(),
                Some(strings.refusals.server_unknown_fix.to_owned()),
            ),
            Self::Spawn(detail) => (
                fill(words.refused_spawn, &[("detail", detail)]),
                Some(words.refused_spawn_fix.to_owned()),
            ),
        }
    }
}

struct Detail {
    label: String,
    moved_from: Option<u16>,
}

type Targets = dyn Fn(&App) -> HashMap<String, Vec<String>>;

/// The kept forwards, remembered in the own folder for the next start.
pub(crate) const FORWARDS_FILE: &str = "forwards.json";

/// The forwards of this computer: they belong to no server, so a switch leaves them open.
pub struct Forwards {
    supervisor: Supervisor<Spawn>,
    details: HashMap<String, Detail>,
    memory: Option<ForwardMemory>,
    probe: Box<dyn Probe>,
    targets: Box<Targets>,
    started: Instant,
    opened: u64,
    ticking: Option<Task<()>>,
    folded: bool,
    /// Closed while their server restarts on our request, to open again under the same number.
    held_back: Vec<system::Forward>,
}

struct Held(Entity<Forwards>);

impl Global for Held {}

struct Ports<'a> {
    probe: &'a dyn Probe,
    memory: Option<&'a ForwardMemory>,
}

impl LocalPorts for Ports<'_> {
    fn free(&self, port: u16) -> bool {
        self.probe.free(port)
    }

    fn borrow(&self) -> Option<u16> {
        self.probe.borrow()
    }

    fn recall(&self, server_id: &str, remote_port: u16) -> Option<u16> {
        self.memory?.recall(server_id, remote_port)
    }
}

impl Forwards {
    /// Made on first use, from the run's source: the demo's never leave the machine.
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let runtime = Runtime::get(cx);
        let (source, ssh) = (runtime.source.clone(), runtime.ssh.clone());
        let forwards = cx.new(|cx| match source {
            Source::Demo => Self::new(
                Spawn::with(|_| Ok(Box::new(Steady))),
                Box::new(SystemPorts),
                None,
                Box::new(demo_targets),
                cx,
            ),
            Source::Electron(_) => Self::new(
                Spawn::ssh(ssh),
                Box::new(SystemPorts),
                None,
                Box::new(ssh_targets),
                cx,
            ),
            Source::Own(folder) => Self::new(
                Spawn::ssh(ssh),
                Box::new(SystemPorts),
                remembered(folder.join(FORWARDS_FILE)),
                Box::new(ssh_targets),
                cx,
            ),
        });

        cx.set_global(Held(forwards.clone()));
        forwards
    }

    /// Only when already made: a quit must not open the kept forwards just to close them.
    pub fn made(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<Held>().map(|held| held.0.clone())
    }

    pub fn new(
        spawn: Spawn,
        probe: Box<dyn Probe>,
        memory: Option<ForwardMemory>,
        targets: Box<Targets>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut forwards = Self {
            supervisor: Supervisor::new(spawn),
            details: HashMap::new(),
            memory,
            probe,
            targets,
            started: cx.background_executor().now(),
            opened: 0,
            ticking: None,
            folded: false,
            held_back: Vec::new(),
        };

        forwards.reopen_kept(cx);
        forwards
    }

    pub fn list(&self) -> Vec<PortForward> {
        self.supervisor
            .forwards()
            .into_iter()
            .chain(self.held_back.iter().cloned())
            .map(|forward| {
                let detail = self.details.get(&forward.id);

                PortForward {
                    label: detail.map_or_else(
                        || forward.remote_port.to_string(),
                        |detail| detail.label.clone(),
                    ),
                    moved_from: detail.and_then(|detail| detail.moved_from),
                    id: forward.id,
                    server_id: forward.server_id,
                    remote_port: forward.remote_port,
                    local_port: forward.local_port,
                    kept: forward.kept,
                    reconnecting: forward.reconnecting,
                }
            })
            .collect()
    }

    pub fn folded(&self) -> bool {
        self.folded
    }

    pub fn toggle_fold(&mut self, cx: &mut Context<Self>) {
        self.folded = !self.folded;
        cx.notify();
    }

    /// The same port of the same server is opened once: a second ask gets the first forward back.
    pub fn open(
        &mut self,
        server_id: &str,
        remote_port: i64,
        label: Option<&str>,
        opening: Opening,
        cx: &mut Context<Self>,
    ) -> Result<PortForward, Refused> {
        let remote_port = system::remote_port(remote_port).map_err(Refused::Port)?;
        let Some(target) = (self.targets)(cx).remove(server_id) else {
            return Err(Refused::UnknownServer);
        };

        if let Some(already) = self.existing(server_id, remote_port, opening.local_port) {
            if opening.keep && !already.kept {
                self.keep(&already.id, true, cx);
            }

            return Ok(self.found(&already.id).unwrap_or(already));
        }

        let chosen = local_port_for(
            server_id,
            remote_port,
            &ForwardOptions {
                local_port: opening.local_port,
                prefer_remote: opening.prefer_remote,
            },
            &Ports {
                probe: self.probe.as_ref(),
                memory: self.memory.as_ref(),
            },
        )
        .map_err(Refused::Port)?;

        self.opened += 1;

        let id = format!("f{}", self.opened);
        let forward = system::Forward {
            id: id.clone(),
            server_id: server_id.to_owned(),
            local_port: chosen.port,
            remote_port,
            kept: opening.keep,
            reconnecting: false,
        };
        let label = label.map_or_else(|| remote_port.to_string(), str::to_owned);

        self.supervisor
            .open(forward, &target, self.now(cx))
            .map_err(Refused::Spawn)?;
        self.details.insert(
            id.clone(),
            Detail {
                label: label.clone(),
                moved_from: chosen.moved_from,
            },
        );

        if let Some(memory) = self.memory.as_mut() {
            if opening.local_port.is_none() {
                written(memory.remember(server_id, remote_port, chosen.port));
            }

            if opening.keep {
                written(memory.keep(KeptForward {
                    server_id: server_id.to_owned(),
                    remote_port,
                    local_port: chosen.port,
                    label,
                }));
            }
        }

        self.follow(cx);
        cx.notify();

        self.found(&id).ok_or(Refused::UnknownServer)
    }

    pub fn close(&mut self, id: &str, cx: &mut Context<Self>) {
        let held_back = self
            .held_back
            .iter()
            .position(|forward| forward.id == id)
            .map(|at| self.held_back.remove(at));
        let Some(forward) = held_back.or_else(|| self.supervisor.close(id)) else {
            return;
        };

        self.details.remove(id);

        if forward.kept
            && let Some(memory) = self.memory.as_mut()
        {
            written(memory.release(&forward.server_id, forward.remote_port));
        }

        cx.notify();
    }

    pub fn keep(&mut self, id: &str, keep: bool, cx: &mut Context<Self>) {
        let Some(forward) = self.found(id) else {
            return;
        };

        self.supervisor.set_kept(id, keep);

        for held in self.held_back.iter_mut().filter(|held| held.id == id) {
            held.kept = keep;
        }

        if let Some(memory) = self.memory.as_mut() {
            written(if keep {
                memory.keep(KeptForward {
                    server_id: forward.server_id,
                    remote_port: forward.remote_port,
                    local_port: forward.local_port,
                    label: forward.label,
                })
            } else {
                memory.release(&forward.server_id, forward.remote_port)
            });
        }

        cx.notify();
    }

    /// On quit: the allow dialogs are refused and every `ssh` ends, the kept ones staying remembered for next start.
    /// The account gate closing: every `ssh -L` ends, a way into the server; the kept ones stay remembered and
    /// `resume` reopens them when the gate next opens.
    pub fn suspend(&mut self, cx: &mut Context<Self>) {
        for forward in self.supervisor.forwards() {
            self.supervisor.close(&forward.id);
        }

        self.details.clear();
        self.held_back.clear();
        self.ticking = None;
        cx.notify();
    }

    /// The server restarts on our request: its forwards end now and read as reconnecting until it is back.
    pub fn hold_back(&mut self, server: &str, cx: &mut Context<Self>) {
        for forward in self.supervisor.forwards() {
            if forward.server_id != server {
                continue;
            }

            self.supervisor.close(&forward.id);
            self.held_back.push(system::Forward {
                reconnecting: true,
                ..forward
            });
        }

        cx.notify();
    }

    pub fn let_go(&mut self, server: &str, cx: &mut Context<Self>) {
        let target = (self.targets)(cx).remove(server);
        let (back, waiting) = std::mem::take(&mut self.held_back)
            .into_iter()
            .partition::<Vec<_>, _>(|forward| forward.server_id == server);

        self.held_back = waiting;

        for forward in back {
            let id = forward.id.clone();
            let opened = target.as_ref().map(|target| {
                let forward = system::Forward {
                    reconnecting: false,
                    ..forward
                };

                self.supervisor.open(forward, target, self.now(cx))
            });

            if !matches!(opened, Some(Ok(()))) {
                self.details.remove(&id);
            }
        }

        self.follow(cx);
        cx.notify();
    }

    /// The kept forwards opened again, as at start.
    pub fn resume(&mut self, cx: &mut Context<Self>) {
        self.reopen_kept(cx);
    }

    pub fn shutdown(&mut self, approvals: &Approvals) {
        integration::shutdown(approvals, &mut self.supervisor);
        self.ticking = None;
    }

    /// After the computer wakes: every kept forward is restarted at once instead of waiting out its backoff.
    pub fn revive(&mut self, cx: &mut Context<Self>) {
        let now = self.now(cx);

        if integration::on_power_event(system::PowerEvent::Resume, &mut self.supervisor, now) {
            self.tick(cx);
        }
    }

    /// One look at every `ssh`: a dropped one goes or comes back, a reopened one shows once it answers.
    pub fn tick(&mut self, cx: &mut Context<Self>) {
        let targets = (self.targets)(cx);
        let before = self.list();
        let ticked = self
            .supervisor
            .tick(self.now(cx), &|server| targets.get(server).cloned());
        let probe = &self.probe;
        let answered = self
            .supervisor
            .confirm_listening(&|port| probe.answers(port));
        let changed = ticked || answered;

        let after = self.list();

        for gone in before
            .iter()
            .filter(|forward| !after.iter().any(|left| left.id == forward.id))
        {
            self.details.remove(&gone.id);

            if gone.kept
                && let Some(memory) = self.memory.as_mut()
            {
                written(memory.release(&gone.server_id, gone.remote_port));
            }
        }

        if changed {
            cx.notify();
        }

        if after.is_empty() {
            self.ticking = None;
        }
    }

    fn found(&self, id: &str) -> Option<PortForward> {
        self.list().into_iter().find(|forward| forward.id == id)
    }

    fn existing(
        &self,
        server_id: &str,
        remote_port: u16,
        local_port: Option<u16>,
    ) -> Option<PortForward> {
        self.list().into_iter().find(|forward| {
            forward.server_id == server_id
                && forward.remote_port == remote_port
                && local_port.is_none_or(|port| forward.local_port == port)
        })
    }

    /// At the start: a forward whose server is gone is let go, one whose port is taken waits for the next start.
    fn reopen_kept(&mut self, cx: &mut Context<Self>) {
        let kept = self
            .memory
            .as_ref()
            .map(|memory| memory.kept().to_vec())
            .unwrap_or_default();
        let targets = (self.targets)(cx);

        for entry in kept {
            if !targets.contains_key(&entry.server_id) {
                if let Some(memory) = self.memory.as_mut() {
                    written(memory.release(&entry.server_id, entry.remote_port));
                }

                continue;
            }

            let _ = self.open(
                &entry.server_id,
                i64::from(entry.remote_port),
                Some(&entry.label),
                Opening {
                    local_port: Some(entry.local_port),
                    prefer_remote: false,
                    keep: true,
                },
                cx,
            );
        }
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.ticking.is_some() {
            return;
        }

        self.ticking = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;

                let going = this
                    .update(cx, |forwards, cx| {
                        forwards.tick(cx);
                        forwards.ticking.is_some()
                    })
                    .unwrap_or(false);

                if !going {
                    break;
                }
            }
        }));
    }

    fn now(&self, cx: &App) -> Duration {
        cx.background_executor()
            .now()
            .saturating_duration_since(self.started)
    }
}

fn remembered(path: PathBuf) -> Option<ForwardMemory> {
    ForwardMemory::open(&path)
        .inspect_err(|error| log::warn!("forwards memory {}: {error}", path.display()))
        .ok()
}

fn written(saved: std::io::Result<()>) {
    if let Err(error) = saved {
        log::warn!("forwards memory not written: {error}");
    }
}

fn ssh_targets(cx: &App) -> HashMap<String, Vec<String>> {
    Servers::get(cx)
        .read(cx)
        .list()
        .iter()
        .filter_map(|server| {
            Runtime::ssh_target(cx, &server.id).map(|target| (server.id.clone(), target.args))
        })
        .collect()
}

fn demo_targets(cx: &App) -> HashMap<String, Vec<String>> {
    Servers::get(cx)
        .read(cx)
        .list()
        .iter()
        .map(|server| (server.id.clone(), vec![server.id.clone()]))
        .collect()
}
