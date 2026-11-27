use contract::{Diag, DoctorCheck, ErrorCode, ServiceState};
use gocompat::sprintf;
use i18n::t;
use serde::Serialize;
use sys::{Command, user};
use time::UtcOffset;

use crate::redact::redact_command;
use crate::{Reader, Result, machine};

const TOOLS: [&[&str]; 6] =
    [&["node", "-v"], &["bun", "-v"], &["pnpm", "-v"], &["java", "-version"], &["claude", "--version"], &["codex", "--version"]];

impl Reader {
    pub fn reboot(&self) -> Result<()> {
        if sys::exec(self.ctx(), Command::new(&["systemctl", "reboot"])).is_err() {
            return Err(protocol::Error::new(ErrorCode::Internal, t!("state.reboot.refused"))
                .with_fix(t!("state.reboot.refused.fix"))
                .into());
        }

        Ok(())
    }

    pub fn doctor(&self) -> Vec<DoctorCheck> {
        let mut checks = self.tool_checks();
        checks.extend(self.service_checks());
        checks.push(self.session_check());
        checks.extend(self.project_checks());

        checks
    }

    fn tool_checks(&self) -> Vec<DoctorCheck> {
        let owner = self.options.tmux.resolved().user;

        TOOLS
            .iter()
            .map(|argv| {
                let ran = user::run(self.ctx(), &owner, argv);
                let out = match &ran {
                    Ok(out) => out.clone(),
                    Err(error) => error.output().map(|out| out.stdout.clone()).unwrap_or_default(),
                };

                DoctorCheck {
                    name: argv[0].to_string(),
                    ok: ran.is_ok(),
                    message: first_line(&out),
                    fix: when(ran.is_err(), || t!("state.doctor.tool.fix", argv[0])),
                }
            })
            .collect()
    }

    fn service_checks(&self) -> Vec<DoctorCheck> {
        self.services(false)
            .into_iter()
            .map(|service| {
                let running = service.state == ServiceState::Running;

                DoctorCheck {
                    name: format!("{} ({})", service.name, service.id),
                    ok: running,
                    message: word(&service.state),
                    fix: when(!running, || t!("state.doctor.service.fix", &service.id)),
                }
            })
            .collect()
    }

    fn session_check(&self) -> DoctorCheck {
        let session = self.options.tmux.resolved().session;
        let found = self.ctx().sys().run(Command::new(&["tmux", "has-session", "-t", &session]));

        DoctorCheck {
            name: t!("state.doctor.session", &session),
            ok: found.is_ok(),
            message: String::new(),
            fix: when(found.is_err(), || t!("state.doctor.session.fix")),
        }
    }

    fn project_checks(&self) -> Vec<DoctorCheck> {
        let ctx = self.ctx();
        let projects = self.projects_root();

        self.registry()
            .projects
            .iter()
            .filter(|project| !project.is_service())
            .map(|project| {
                let dir = project.path(&projects);
                let present = sys::file::exists(ctx, &dir);

                DoctorCheck {
                    name: project.name.clone(),
                    ok: present,
                    message: when(!present, || t!("state.dir.absent", &dir)),
                    fix: when(!present, || t!("state.project.sync.fix", &project.name)),
                }
            })
            .collect()
    }

    pub fn diag(&self) -> Diag {
        let now = self.now().to_offset(UtcOffset::UTC);
        let machine = machine(self.ctx(), &self.options.agent_version);

        let mut report = String::new();

        report += &sprintf!(
            "pupitred %s · %s · %s %s · %s\n",
            &machine.agent_version,
            &machine.hostname,
            &machine.os,
            &machine.version,
            &machine.arch
        );
        report += &(t!("state.diag.license", self.license().as_str()) + "\n");
        report += &(t!(
            "state.diag.machine",
            machine.load[0],
            machine.load[1],
            machine.load[2],
            machine.ram_used_mb,
            machine.ram_total_mb,
            machine.disk_free_gb,
            machine.disk_total_gb,
            go_duration(machine.uptime_s)
        ) + "\n");

        report += &format!("\n{}\n", t!("state.diag.services"));
        for service in self.services(false) {
            report += &sprintf!("  %-24s %-8s %s\n", &service.id, word(&service.state), &service.version);
        }

        report += &format!("\n{}\n", t!("state.diag.projects"));
        for project in self.projects() {
            report += &sprintf!("  %-24s %-9s %s\n", &project.name, word(&project.state), &project.branch);

            for process in project.processes.unwrap_or_default() {
                report += &sprintf!("    %-22s %-9s port %d\n", &process.id, word(&process.state), process.port);
            }
        }

        report += &format!("\n{}\n", t!("state.diag.sessions"));
        for session in self.sessions_list() {
            report += &sprintf!(
                "  %-8d %-7s %5d %s %s\n",
                session.pid,
                &session.kind,
                session.ram_mb,
                t!("state.diag.megabytes"),
                redact_command(&session.command)
            );
        }

        report += &format!("\n{}\n", t!("state.diag.doctor"));
        for check in self.doctor() {
            report += &sprintf!("  %s %-30s %s\n", mark(check.ok), &check.name, &check.message);
        }

        Diag { generated_at: gocompat::time::rfc3339(now), report }
    }
}

/// How Go prints a string type: the enum's wire value.
fn word<T: Serialize>(value: &T) -> String {
    gocompat::json::to_value(value).as_str().unwrap_or_default().to_string()
}

/// time.Duration.String of whole seconds: 27h46m5s, 3m0s, 5s, 0s.
fn go_duration(seconds: i64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);

    match (hours, minutes) {
        (0, 0) => format!("{seconds}s"),
        (0, _) => format!("{minutes}m{seconds}s"),
        _ => format!("{hours}h{minutes}m{seconds}s"),
    }
}

fn mark(ok: bool) -> &'static str {
    if ok { "ok" } else { "KO" }
}

fn first_line(out: &str) -> String {
    out.trim().split('\n').next().unwrap_or_default().to_string()
}

fn when(condition: bool, text: impl FnOnce() -> String) -> String {
    if condition { text() } else { String::new() }
}
