use contract::Manifest;
use modules::{Context, Outcome, Preflighter, Result, Status, port_taken, problems};
use runtime::mise;
use sys::{file, systemd, user};

use super::manifest::manifest;
use crate::agents::{HOME, USER};
use crate::gateway::Gateway;
use crate::running;

pub const PROGRAM: &str = "t3";
pub const UNIT: &str = "pupitre-t3code";

pub(super) const CLI: mise::Cli = mise::Cli { tool: "npm:t3", program: PROGRAM };
pub(super) const UNIT_PATH: &str = "/etc/systemd/system/pupitre-t3code.service";

/// The launcher fetches the runtime of its own version here, verified against the release's sums.
pub(super) const RUNTIME_DIR: &str = "/home/dev/.t3/runtime";
pub(super) const VERSIONS_DIR: &str = "/home/dev/.t3/runtime/versions";

/// The launcher writes this marker last, once the runtime it fetched answers.
const COMPLETE_MARKER: &str = ".install-complete";

/// The launcher makes these world-writable, relative to the home; nothing else under it is.
const OPENED_BY_LAUNCHER: [&str; 3] = [".t3", ".t3/runtime", ".t3/runtime/versions"];

const GATEWAY: Gateway = Gateway { unit: UNIT, unit_path: UNIT_PATH, env_path: "" };

pub(super) fn port(ctx: &Context) -> i64 {
    ctx.int("port")
}

fn unit_content(port: i64) -> String {
    format!(
        "[Unit]
Description=T3 Code server
After=network-online.target

[Service]
Type=simple
User={USER}
WorkingDirectory={HOME}
Environment=PATH={}:{}:/usr/local/bin:/usr/bin:/bin
ExecStart={} serve --host 127.0.0.1 --port {port} --no-browser
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
",
        mise::BIN_DIR,
        mise::SHIMS_DIR,
        CLI.path()
    )
}

/// The shim runs the newest launcher mise holds, and an upgrade may leave the previous one listed before it.
fn launcher_version(ctx: &Context) -> String {
    mise::versions(ctx, CLI.tool)
        .into_iter()
        .filter(|version| version != mise::LATEST)
        .max_by_key(|version| release_order(version))
        .unwrap_or_default()
}

fn release_order(version: &str) -> Vec<u64> {
    version.split(['.', '-']).map(|part| part.parse().unwrap_or(0)).collect()
}

fn runtime_ready(ctx: &Context, version: &str) -> bool {
    !version.is_empty() && file::exists(ctx, &format!("{VERSIONS_DIR}/{version}/{COMPLETE_MARKER}"))
}

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !CLI.present(ctx) {
            return Ok(Status::default());
        }

        Ok(Status { installed: true, configured: file::exists(ctx, UNIT_PATH), version: launcher_version(ctx), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        CLI.install(ctx)?;
        fetch_runtime(ctx)?;

        close_runtime(ctx)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        GATEWAY.service(ctx, true, unit_content(port(ctx)).as_bytes(), false)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        let before = launcher_version(ctx);

        CLI.upgrade(ctx)?;
        fetch_runtime(ctx)?;
        close_runtime(ctx)?;
        GATEWAY.service(ctx, true, unit_content(port(ctx)).as_bytes(), launcher_version(ctx) != before)?;

        prune_runtimes(ctx)
    }

    /// Projects, threads and paired devices stay under ~/.t3/userdata; only what the launcher fetched goes.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        GATEWAY.disable(ctx)?;
        CLI.remove(ctx)?;

        remove_runtime(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = running(self.check(ctx)?);

        if file::exists(ctx, UNIT_PATH) {
            status.state = systemd::state(ctx, UNIT);
            status.unit = UNIT.into();
            status.port = port(ctx);
        }

        Ok(status)
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }
}

impl Preflighter for Module {
    fn preflight(&self, ctx: &Context) -> Vec<contract::FieldProblem> {
        problems([port_taken(ctx, "port")])
    }
}

/// Fetched now rather than at the service's first start, so a pairing right after the install finds a server.
fn fetch_runtime(ctx: &Context) -> Result<()> {
    ctx.step("fetch-runtime", || {
        if runtime_ready(ctx, &launcher_version(ctx)) {
            return Ok(Outcome::Skipped);
        }

        user::run(ctx, USER, &[CLI.path().as_str(), "--version"])?;

        Ok(Outcome::Done)
    })
}

fn close_runtime(ctx: &Context) -> Result<()> {
    ctx.step("close-runtime", || {
        let open: Vec<String> = OPENED_BY_LAUNCHER
            .iter()
            .filter(|rel| ctx.sys().stat_in(HOME, rel).is_ok_and(|node| node.mode & 0o022 != 0))
            .map(|rel| format!("{HOME}/{rel}"))
            .collect();

        if open.is_empty() {
            return Ok(Outcome::Skipped);
        }

        let mut argv = vec!["chmod".to_string(), "0755".to_string()];
        argv.extend(open);
        user::run(ctx, USER, &argv)?;

        Ok(Outcome::Done)
    })
}

/// Each release is a few hundred megabytes: only the one the launcher runs stays.
fn prune_runtimes(ctx: &Context) -> Result<()> {
    ctx.step("prune-runtimes", || {
        let current = launcher_version(ctx);
        if !runtime_ready(ctx, &current) {
            return Ok(Outcome::Skipped);
        }

        let stale: Vec<String> = file::list(ctx, VERSIONS_DIR)?
            .into_iter()
            .filter(|entry| entry.dir && entry.name != current)
            .map(|entry| format!("{VERSIONS_DIR}/{}", entry.name))
            .collect();

        if stale.is_empty() {
            return Ok(Outcome::Skipped);
        }

        let mut argv = vec!["rm".to_string(), "-rf".to_string()];
        argv.extend(stale);
        user::run(ctx, USER, &argv)?;

        Ok(Outcome::Done)
    })
}

fn remove_runtime(ctx: &Context) -> Result<()> {
    ctx.step("remove-runtime", || {
        if !file::exists(ctx, RUNTIME_DIR) {
            return Ok(Outcome::Skipped);
        }

        user::run(ctx, USER, &["rm", "-rf", RUNTIME_DIR])?;

        Ok(Outcome::Done)
    })
}
