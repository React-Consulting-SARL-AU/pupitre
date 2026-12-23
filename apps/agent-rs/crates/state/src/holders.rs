use std::collections::BTreeMap;
use std::sync::LazyLock;

use contract::ErrorCode;
use i18n::t;
use regex::Regex;
use sys::Command;

use crate::Reader;
use crate::processes::ProcessTable;

static LISTENER_PID: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"pid=(\d+)"));

impl Reader {
    /// A gateway's backends listen on ports no registry row declares: ss names their pids, the ps tree the project window above them.
    pub(crate) fn holders(&self, table: &ProcessTable, panes: &BTreeMap<i64, String>) -> BTreeMap<i64, String> {
        let mut held = BTreeMap::new();

        let Ok(out) = self.ctx().sys().run(Command::new(&["ss", "-ltnpH"])) else {
            return held;
        };

        for line in out.stdout.split('\n') {
            let (port, pids) = listener(line);

            for pid in pids {
                let window = table.window(pid, panes);
                if registry::split_window(&window).is_some() {
                    held.insert(port, window);

                    break;
                }
            }
        }

        held
    }

    /// ss and ps cost a fork each, so only once one of the ports answers.
    pub(crate) fn live_holders(&self, ports: &[i64]) -> BTreeMap<i64, String> {
        let listening = sys::net::listening(self.ctx());

        if ports.iter().any(|port| listening.has(*port)) {
            return self.holders(&self.processes(), &self.panes());
        }

        BTreeMap::new()
    }

    pub(crate) fn port_held(&self, window: &str, port: i64, holder: &str) -> modules::Error {
        let project = registry::split_window(holder).map(|(project, _)| project).unwrap_or_default();

        protocol::Error::new(ErrorCode::BadRequest, t!("state.port.held", window, port, holder))
            .with_fix(t!("state.port.held.fix", project, window, self.free_port_from(port)))
            .into()
    }

    pub(crate) fn held_ports(&self, project: &registry::Project) -> Vec<String> {
        let ports: Vec<i64> = project.processes.iter().flat_map(registry::Process::ports).collect();
        let held = self.live_holders(&ports);

        let mut warnings = Vec::new();

        for process in &project.processes {
            let window = project.window(&process.id);

            for port in process.ports() {
                let holder = elsewhere(&held, port, &window);
                if !holder.is_empty() {
                    warnings.push(t!("state.project.warning.port", port, &window, holder, self.free_port_from(port)));
                }
            }
        }

        warnings
    }

    /// The ports the project declared that still answer once it is stopped, each with the program behind it.
    pub(crate) fn still_taken(&self, project: &registry::Project) -> Vec<String> {
        let ours = project.processes.iter().filter(|process| !process.is_service()).flat_map(registry::Process::ports);
        let listening = sys::net::listening(self.ctx());
        let taken: Vec<i64> = ours.filter(|port| listening.has(*port)).collect();
        if taken.is_empty() {
            return Vec::new();
        }

        let out = self.ctx().sys().run(Command::new(&["ss", "-ltnpH"])).unwrap_or_default();
        let holders: BTreeMap<i64, Vec<i64>> = out.stdout.split('\n').map(listener).collect();
        let table = self.processes();

        taken
            .into_iter()
            .map(|port| {
                let holder = holders.get(&port).and_then(|pids| pids.first()).copied().unwrap_or_default();
                let warning = match table.program(holder) {
                    Some(program) => t!("state.project.warning.taken", port, program, holder),
                    None => t!("state.project.warning.takenUnknown", port),
                };

                self.ctx().log(&format!("{}: {warning}", project.name));

                warning
            })
            .collect()
    }

    fn free_port_from(&self, port: i64) -> i64 {
        self.registry().free_port(port, &sys::net::listening(self.ctx()).0)
    }
}

fn listener(line: &str) -> (i64, Vec<i64>) {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() < 4 {
        return (0, Vec::new());
    }

    let local = fields[3];
    let Ok(port) = local[local.rfind(':').map_or(0, |at| at + 1)..].parse::<i64>() else {
        return (0, Vec::new());
    };

    let pids = LISTENER_PID.captures_iter(line).filter_map(|found| found[1].parse().ok()).collect();

    (port, pids)
}

/// The other project window that holds this window's port; empty when it is free, its own, or held outside any project.
pub(crate) fn elsewhere(held: &BTreeMap<i64, String>, port: i64, window: &str) -> String {
    match held.get(&port) {
        Some(holder) if holder != window => holder.clone(),
        _ => String::new(),
    }
}
