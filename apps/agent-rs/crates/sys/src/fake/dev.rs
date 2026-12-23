use std::collections::BTreeSet;

use gocompat::fmt::quote;
use gocompat::sprintf;

use super::{FakeState, FakeView, Proc, after, fail, printed};
use crate::{Output, Result};

const FIRST_PANE_PID: i64 = 4000;
const ENV_OPTION: &str = "@pupitre_env";
const TMUX_SESSION: &str = "pupitre";

impl FakeState {
    /// Nothing else in the fake makes a port answer.
    pub fn serves(&mut self, window: &str, port: i64) {
        self.binds.insert(window.to_string(), port);
    }

    /// A port the window's process opens beside its own, as a gateway's backends do.
    pub fn also_serves(&mut self, window: &str, port: i64) {
        self.backends.insert(port, window.to_string());

        if self.windows.contains_key(window) {
            self.listen.insert(port);
        }
    }

    /// A second window under the name, as a start whose last stop failed leaves one.
    pub fn duplicates(&mut self, window: &str) {
        let pid = FIRST_PANE_PID + (self.windows.len() + self.twins.len()) as i64 + 100;

        self.twins.entry(window.to_string()).or_default().push(pid);
    }

    pub fn splits(&mut self, window: &str) {
        self.split.insert(window.to_string());
    }

    /// The pane stays as a corpse; a status of -1 stands for a signal, which leaves no status.
    pub fn dies(&mut self, window: &str, status: i64) {
        self.dead.insert(window.to_string(), status);

        for port in self.ports(window) {
            self.listen.remove(&port);
        }
    }

    fn ports(&self, window: &str) -> Vec<i64> {
        let bound = self.binds.get(window).copied();
        let opened = self.backends.iter().filter(|(_, owner)| *owner == window).map(|(port, _)| *port);

        bound.into_iter().chain(opened).collect()
    }

    fn holder(&self, port: i64) -> Option<i64> {
        if let Some((window, _)) = self.binds.iter().find(|(_, bound)| **bound == port) {
            return self.windows.get(window).copied();
        }

        self.backends.get(&port).and_then(|window| self.windows.get(window)).copied()
    }

    /// Commands separated by a bare ";" run in turn, and the first refusal ends the call.
    pub(super) fn tmux(&mut self, args: &[String]) -> Result<Output> {
        let mut out = Output::default();

        for command in args.split(|arg| arg == ";") {
            out.stdout.push_str(&self.tmux_one(command)?.stdout);
        }

        Ok(out)
    }

    fn tmux_one(&mut self, args: &[String]) -> Result<Output> {
        let (action, target, name) = parse_tmux(args);

        match action.as_str() {
            "has-session" if !self.sessions.contains(&target) => return fail("tmux", &format!("can't find session: {target}")),
            "has-session" => {}
            "new-session" => {
                self.sessions.insert(target.clone());
                self.mutate(format!("tmux new-session {target}"));
            }
            "link-window" => return self.link_window(args),
            "list-sessions" => return Ok(printed(&self.session_list())),
            "kill-session" => {
                if !self.sessions.remove(&target) {
                    return fail("tmux", &format!("can't find session: {target}"));
                }

                self.views.remove(&target);
                self.mutate(format!("tmux kill-session {target}"));
            }
            "new-window" => {
                if !self.sessions.contains(&target) {
                    return fail("tmux", &format!("can't find session: {target}"));
                }

                self.open_window(&name);
            }
            "kill-window" => {
                let session = target.split(':').next().unwrap_or_default();
                if self.sessions.contains(session) && session != TMUX_SESSION {
                    self.mutate(format!("tmux kill-window {target}"));

                    return Ok(Output::default());
                }

                let (window, twin) = match self.window(&target) {
                    Ok(found) => found,
                    Err(refusal) => return fail("tmux", &refusal),
                };

                match twin {
                    Some(twin) => {
                        if let Some(twins) = self.twins.get_mut(&window) {
                            twins.remove(twin);
                        }

                        self.mutate(format!("tmux kill-window {target}"));
                    }
                    None => self.close_window(&window),
                }
            }
            "list-panes" | "list-windows" => {
                if args.iter().any(|arg| arg == "-a") {
                    return Ok(printed(&self.activity()));
                }

                if !self.sessions.contains(&target) {
                    return fail("tmux", &format!("can't find session: {target}"));
                }

                // The agent's locale is not UTF-8, where tmux prints a control character of the format as "_".
                if let Some(format) = args.iter().position(|arg| arg == "-F").and_then(|at| args.get(at + 1))
                    && format.chars().any(char::is_control)
                {
                    return fail("tmux", &format!("a format with a control character comes back mangled: {}", quote(format)));
                }

                return Ok(printed(&self.panes(action == "list-panes")));
            }
            "send-keys" | "pipe-pane" | "set-option" => {
                let window = match self.window(&target) {
                    Ok((window, _)) => window,
                    Err(refusal) => return fail("tmux", &refusal),
                };

                if action == "set-option"
                    && let Some(at) = args.iter().position(|arg| arg == ENV_OPTION)
                    && let Some(value) = args.get(at + 1)
                {
                    self.window_env.insert(window, value.clone());
                }

                self.mutate(format!("tmux {action} {target}"));
            }
            _ => return fail("tmux", &format!("unknown command: {action}")),
        }

        Ok(Output::default())
    }

    /// A session's own window is dropped by the caller right after: only the linked one matters.
    fn link_window(&mut self, args: &[String]) -> Result<Output> {
        let mut source = String::new();
        let mut destination = String::new();

        for (index, arg) in args.iter().enumerate().take(args.len().saturating_sub(1)) {
            match arg.as_str() {
                "-s" => source = after(args, index).to_string(),
                "-t" => destination = exact(after(args, index)),
                _ => {}
            }
        }

        let window = match self.window(&source) {
            Ok((window, _)) => window,
            Err(refusal) => return fail("tmux", &refusal),
        };

        let session = destination.split(':').next().unwrap_or_default().to_string();
        if !self.sessions.contains(&session) {
            return fail("tmux", &format!("can't find session: {session}"));
        }

        self.views.insert(session.clone(), FakeView { window: window.clone(), attached: 0, created: Some(self.now) });
        self.mutate(format!("tmux link-window {window} {session}"));

        Ok(Output::default())
    }

    fn session_list(&self) -> String {
        let mut out = String::new();

        for name in &self.sessions {
            let view = self.views.get(name).cloned().unwrap_or_default();
            let created = view.created.unwrap_or(self.now);

            out.push_str(&format!("{name}|{}|{}\n", view.attached, created.unix_timestamp()));
        }

        out
    }

    fn open_window(&mut self, name: &str) {
        self.dead.remove(name);
        self.window_env.remove(name);

        let pid = FIRST_PANE_PID + self.windows.len() as i64;
        self.windows.insert(name.to_string(), pid);
        self.uptimes.insert(pid, 42);

        for port in self.ports(name) {
            self.listen.insert(port);
        }

        self.mutate(format!("tmux new-window {name}"));
    }

    /// tmux refuses a name two windows carry, never an @pid id; the twin index is None for the window itself.
    fn window(&self, target: &str) -> std::result::Result<(String, Option<usize>), String> {
        if let Some(id) = target.strip_prefix('@') {
            let pid: i64 = id.parse().unwrap_or(0);

            if let Some((name, _)) = self.windows.iter().find(|(_, own)| **own == pid) {
                return Ok((name.clone(), None));
            }

            for (name, twins) in &self.twins {
                if let Some(at) = twins.iter().position(|twin| *twin == pid) {
                    return Ok((name.clone(), Some(at)));
                }
            }

            return Err(format!("can't find window: {target}"));
        }

        let name = window_name(target);
        if !self.windows.contains_key(&name) || self.twins.get(&name).is_some_and(|twins| !twins.is_empty()) {
            return Err(format!("can't find window: {name}"));
        }

        Ok((name, None))
    }

    /// The closed terminal hangs up on the pane's tree; what ignores it goes on, orphaned to init.
    fn hang_up(&mut self, pid: i64) {
        let children: Vec<i64> = self.procs.values().filter(|proc| proc.ppid == pid).map(|proc| proc.pid).collect();

        if !self.stubborn.contains(&pid) {
            self.procs.remove(&pid);
        }

        for child in children {
            self.hang_up(child);
        }

        if let Some(proc) = self.procs.get_mut(&pid) {
            proc.ppid = 1;
        }
    }

    fn close_window(&mut self, name: &str) {
        self.dead.remove(name);
        self.split.remove(name);
        self.window_env.remove(name);
        self.uptimes.remove(&self.windows.get(name).copied().unwrap_or(0));

        let ports = self.ports(name);
        if let Some(pane) = self.windows.remove(name) {
            self.hang_up(pane);
        }

        // A session left without a window ends, as tmux ends it.
        let emptied: Vec<String> = self.views.iter().filter(|(_, view)| view.window == name).map(|(session, _)| session.clone()).collect();
        for session in emptied {
            self.views.remove(&session);
            self.sessions.remove(&session);
        }

        for port in ports {
            self.listen.remove(&port);
        }

        self.mutate(format!("tmux kill-window {name}"));
    }

    fn panes(&self, with_pid: bool) -> String {
        let mut out = String::new();

        for (name, pid) in &self.windows {
            if !with_pid {
                out.push_str(&format!("{name}\n"));

                continue;
            }

            let env = self.window_env.get(name).map(String::as_str).unwrap_or_default();

            out.push_str(&format!("@{pid}|{name}|{pid}|{}|{env}\n", self.liveness(name)));

            if self.split.contains(name) {
                out.push_str(&format!("@{pid}|{name}|{}|alive||{env}\n", pid + 1));
            }

            for twin in self.twins.get(name).into_iter().flatten() {
                out.push_str(&format!("@{twin}|{name}|{twin}|alive||\n"));
            }
        }

        out
    }

    fn activity(&self) -> String {
        let mut out = String::new();

        for (name, pid) in &self.windows {
            let moved = self.activity.get(name).copied().unwrap_or(self.now);

            out.push_str(&format!("{pid} {}\n", moved.unix_timestamp()));
        }

        out
    }

    /// A pane killed by a signal prints "dead" with no status.
    fn liveness(&self, window: &str) -> String {
        match self.dead.get(window) {
            None => "alive|".to_string(),
            Some(status) if *status < 0 => "dead|".to_string(),
            Some(status) => format!("dead|{status}"),
        }
    }

    /// A seeded answer wins: the probe reads processes there, the project state only ports.
    pub(super) fn ss(&self) -> Output {
        if let Some(seeded) = self.replies.get("ss") {
            return printed(seeded);
        }

        let mut out = String::new();

        for port in &self.listen {
            out.push_str(&format!("LISTEN 0      511          127.0.0.1:{port}          0.0.0.0:*"));

            if let Some(pid) = self.holder(*port) {
                out.push_str(&format!("    users:((\"node\",pid={pid},fd=23))"));
            }

            out.push('\n');
        }

        printed(&out)
    }

    pub(super) fn ps(&self, args: &[String]) -> Output {
        if let Some(seeded) = self.replies.get("ps") {
            return printed(seeded);
        }

        let (columns, wanted) = parse_ps(args);
        let mut out = String::new();

        for proc in self.processes() {
            if wanted.as_ref().is_some_and(|wanted| !wanted.contains(&proc.pid)) {
                continue;
            }

            out.push_str(&render(&proc, &columns).join(" "));
            out.push('\n');
        }

        printed(&out)
    }

    /// Fake tmux panes are processes too, so a transcript that never spawns one still sees its window in ps.
    fn processes(&self) -> Vec<Proc> {
        let mut rows: Vec<Proc> = self.procs.values().cloned().collect();

        for (pid, seconds) in &self.uptimes {
            if !self.procs.contains_key(pid) {
                rows.push(Proc {
                    pid: *pid,
                    ppid: 1,
                    etimes: *seconds,
                    user: "dev".to_string(),
                    comm: "zsh".to_string(),
                    args: "/bin/zsh".to_string(),
                    ..Proc::default()
                });
            }
        }

        rows.sort_by_key(|proc| proc.pid);

        rows
    }

    pub(super) fn find(&self, args: &[String]) -> Output {
        if let Some(seeded) = self.replies.get("find") {
            return printed(seeded);
        }

        let root = format!("{}/", args.first().map(String::as_str).unwrap_or_default().trim_end_matches('/'));
        let ending = if args.iter().any(|arg| arg == "-print0") { "\0" } else { "\n" };

        let out: String = self.files.keys().filter(|path| path.starts_with(&root)).map(|path| format!("{path}{ending}")).collect();

        printed(&out)
    }
}

fn parse_ps(args: &[String]) -> (Vec<String>, Option<BTreeSet<i64>>) {
    let mut columns = Vec::new();
    let mut wanted = None;
    let mut index = 0;

    while index < args.len() {
        let arg = &args[index];

        if arg == "-p" && index + 1 < args.len() {
            wanted = Some(args[index + 1].split(',').map(|pid| pid.parse().unwrap_or(0)).collect());
            index += 1;
        } else if arg.ends_with('o') && arg.starts_with('-') && index + 1 < args.len() {
            columns.extend(
                args[index + 1].split(',').map(|column| column.trim_end_matches('=')).filter(|name| !name.is_empty()).map(str::to_string),
            );
            index += 1;
        }

        index += 1;
    }

    (columns, wanted)
}

fn render(proc: &Proc, columns: &[String]) -> Vec<String> {
    columns
        .iter()
        .filter_map(|column| match column.as_str() {
            "pid" => Some(proc.pid.to_string()),
            "ppid" => Some(proc.ppid.to_string()),
            "rss" => Some(proc.rss.to_string()),
            "etimes" => Some(proc.etimes.to_string()),
            "pcpu" => Some(sprintf!("%.1f", proc.cpu)),
            "user" => Some(proc.user.clone()),
            "comm" => Some(proc.comm.clone()),
            "args" => Some(proc.args.clone()),
            _ => None,
        })
        .collect()
}

fn parse_tmux(args: &[String]) -> (String, String, String) {
    let mut action = String::new();
    let mut target = String::new();
    let mut name = String::new();
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            // list-panes -s is a flag but new-session -s takes the session name: only a non-flag word is a value.
            "-t" | "-s" => {
                if let Some(value) = args.get(index + 1).filter(|value| !value.starts_with('-')) {
                    target = exact(value);
                    index += 1;
                }
            }
            "-n" => {
                if let Some(value) = args.get(index + 1) {
                    name = value.clone();
                    index += 1;
                }
            }
            "-c" | "-F" | "-e" | "-x" | "-y" => index += 1,
            word if !word.starts_with('-') && action.is_empty() => action = word.to_string(),
            _ => {}
        }

        index += 1;
    }

    (action, target, name)
}

fn window_name(target: &str) -> String {
    match target.split_once(':') {
        Some((_, window)) => window.strip_prefix('=').unwrap_or(window).to_string(),
        None => target.to_string(),
    }
}

/// tmux's exact-match "=" may prefix both the session and the window: =pupitre:=web.
fn exact(target: &str) -> String {
    let (session, window) = match target.split_once(':') {
        Some((session, window)) => (session, Some(window)),
        None => (target, None),
    };

    let session = session.strip_prefix('=').unwrap_or(session);

    match window {
        Some(window) => format!("{session}:{}", window.strip_prefix('=').unwrap_or(window)),
        None => session.to_string(),
    }
}
