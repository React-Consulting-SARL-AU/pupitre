use std::collections::BTreeMap;

use contract::{FieldProblem, Manifest, PROBLEM_FORMAT};
use gocompat::json::Value;
use i18n::t;
use modules::{Context, Outcome, Preflighter, Result, Status, problems};
use serde::Serialize;
use sys::{Command, apt, file, host, systemd, user};

use super::ID;
use super::manifest::manifest;
use super::published::{HOST_BINDING_OPTION, open_containers, open_networks, published_warning};
use crate::shell;

pub const UNIT: &str = "docker";

const ENGINE_PKG: &str = "docker-ce";
const CLI_PKG: &str = "docker-ce-cli";
const RUNTIME_PKG: &str = "containerd.io";
const COMPOSE_PKG: &str = "docker-compose-plugin";
const BUILDX_PKG: &str = "docker-buildx-plugin";

const GROUP: &str = "docker";

const KEY_URL: &str = "https://download.docker.com/linux/ubuntu/gpg";
const KEYRING_DIR: &str = "/etc/apt/keyrings";
const KEYRING_PATH: &str = "/etc/apt/keyrings/docker.asc";
pub(super) const SOURCE_PATH: &str = "/etc/apt/sources.list.d/docker.list";

const CONFIG_DIR: &str = "/etc/docker";
pub(super) const CONFIG_PATH: &str = "/etc/docker/daemon.json";

const DEFAULT_LOG_SIZE: &str = "10m";
const LOG_FILES: &str = "3";

/// Docker's NAT rules run before ufw's: a port published on every address is open whatever the firewall denies.
const PUBLISHED_ADDRESS: &str = "127.0.0.1";

#[derive(Serialize)]
struct Daemon {
    #[serde(rename = "data-root", skip_serializing_if = "String::is_empty")]
    data_root: String,
    /// "ip" binds only the default bridge; this binds the networks created later by docker network create and compose.
    #[serde(rename = "default-network-opts")]
    default_network_opts: BTreeMap<String, BTreeMap<String, String>>,
    ip: String,
    /// Keeps containers running across a daemon restart, so a config rewrite or an upgrade costs no project its database.
    #[serde(rename = "live-restore")]
    live_restore: bool,
    #[serde(rename = "log-driver")]
    log_driver: String,
    #[serde(rename = "log-opts")]
    log_opts: BTreeMap<String, String>,
}

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !apt::installed(ctx, ENGINE_PKG) {
            return Ok(Status::default());
        }

        let version = apt::version(ctx, ENGINE_PKG)?;

        Ok(Status { installed: true, version, configured: file::exists(ctx, CONFIG_PATH), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("add-repository", || {
            let list = repository(&host::codename(ctx));
            if file::exists(ctx, KEYRING_PATH) && file::same(ctx, SOURCE_PATH, list.as_bytes()) {
                return Ok(Outcome::Skipped);
            }

            ctx.sys().mkdir_all(KEYRING_DIR, 0o755)?;
            apt::download_key(ctx, KEY_URL, KEYRING_PATH)?;
            sys::exec(ctx, Command::new(&["chmod", "0644", KEYRING_PATH]))?;
            file::write_atomic(ctx, SOURCE_PATH, list.as_bytes(), 0o644)?;
            apt::refresh_added(ctx, SOURCE_PATH, &[KEYRING_PATH])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("install-engine", || {
            let missing = apt::missing(ctx, &packages(ctx.bool("compose")));
            if missing.is_empty() {
                return Ok(Outcome::Skipped);
            }

            apt::install(ctx, &missing)?;

            Ok(Outcome::Done)
        })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let mut changed = false;

        ctx.step("write-daemon-config", || {
            let content = config(ctx);
            if file::same(ctx, CONFIG_PATH, &content) {
                return Ok(Outcome::Skipped);
            }

            ctx.sys().mkdir_all(CONFIG_DIR, 0o755)?;

            changed = true;

            file::write_atomic(ctx, CONFIG_PATH, &content, 0o644)?;

            Ok(Outcome::Done)
        })?;

        // Without the group every docker command needs sudo, and the agents running as dev would stop at the first one.
        ctx.step("join-docker-group", || {
            if user::groups(ctx, shell::USER)?.iter().any(|group| group == GROUP) {
                return Ok(Outcome::Skipped);
            }

            sys::exec(ctx, Command::new(&["usermod", "-aG", GROUP, shell::USER]))?;

            // A new group only reaches shells opened after it; the running tmux server keeps its old list.
            ctx.warn(&t!("warn.docker.group.reopen", shell::USER, GROUP));

            Ok(Outcome::Done)
        })?;

        ctx.step("enable-service", || {
            if systemd::active(ctx, UNIT) && !changed {
                return Ok(Outcome::Skipped);
            }

            systemd::enable(ctx, UNIT)?;
            systemd::restart(ctx, UNIT)?;

            Ok(Outcome::Done)
        })?;

        check_published_ports(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-engine", || {
            let mut touched = false;

            for pkg in packages(ctx.bool("compose")) {
                if !apt::installed(ctx, pkg) {
                    continue;
                }

                touched |= apt::upgrade(ctx, pkg)?;
            }

            Ok(if touched { Outcome::Done } else { Outcome::Skipped })
        })?;

        self.configure(ctx)
    }

    /// Images, volumes and containers are the client's: /var/lib/docker stays.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        ctx.step("stop-service", || {
            if !systemd::active(ctx, UNIT) {
                return Ok(Outcome::Skipped);
            }

            systemd::disable(ctx, UNIT)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-engine", || {
            let installed: Vec<&str> = packages(true).into_iter().filter(|pkg| apt::installed(ctx, pkg)).collect();
            if installed.is_empty() {
                return Ok(Outcome::Skipped);
            }

            apt::remove(ctx, &installed)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-config", || {
            let mut cleared = false;

            for path in [CONFIG_PATH, SOURCE_PATH] {
                cleared |= file::remove(ctx, path)?;
            }

            Ok(if cleared { Outcome::Done } else { Outcome::Skipped })
        })
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = systemd::state(ctx, UNIT);
        status.unit = UNIT.into();

        Ok(status)
    }
}

impl Preflighter for Module {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem> {
        problems([data_root_moved(ctx)])
    }
}

/// Moving the data root under running containers restarts dockerd on an empty root: their volumes vanish from its view.
fn data_root_moved(ctx: &Context) -> Option<FieldProblem> {
    let held = ctx.held("data_root");
    let wanted = ctx.string("data_root");
    let wanted = wanted.trim();

    if held.is_null() || printed(&held).trim() == wanted || !containers_running(ctx) {
        return None;
    }

    Some(FieldProblem {
        module: ID.into(),
        field: "data_root".into(),
        code: PROBLEM_FORMAT.into(),
        message: t!("field.docker.data_root.busy", wanted),
        ..FieldProblem::default()
    })
}

/// fmt.Sprint of a value decoded into any.
fn printed(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => {
            number.as_f64().map(|float| gocompat::json::format_float(float, false)).unwrap_or_else(|| number.to_string())
        }
        other => other.to_string(),
    }
}

pub(super) fn containers_running(ctx: &Context) -> bool {
    ctx.sys().run(Command::new(&["docker", "ps", "--quiet"])).is_ok_and(|out| !out.stdout.trim().is_empty())
}

/// dockerd rebuilds its default bridge only on a restart with no container running; otherwise the open ports are reported.
fn check_published_ports(ctx: &Context) -> Result<()> {
    ctx.step("check-published-ports", || {
        let mut networks = open_networks(ctx);
        let mut outcome = Outcome::Skipped;

        if networks.iter().any(|network| network.is_default_bridge()) && !containers_running(ctx) {
            systemd::restart(ctx, UNIT)?;

            networks = open_networks(ctx);
            outcome = Outcome::Done;
        }

        let containers = open_containers(ctx);
        if !networks.is_empty() || !containers.is_empty() {
            ctx.warn(&published_warning(&networks, &containers));
        }

        Ok(outcome)
    })
}

fn packages(compose: bool) -> Vec<&'static str> {
    let mut list = vec![ENGINE_PKG, CLI_PKG, RUNTIME_PKG];
    if compose {
        list.extend([COMPOSE_PKG, BUILDX_PKG]);
    }

    list
}

pub(super) fn config(ctx: &Context) -> Vec<u8> {
    let size = ctx.string("log_max_size");
    let size = match size.trim() {
        "" => DEFAULT_LOG_SIZE,
        chosen => chosen,
    };

    let daemon = Daemon {
        data_root: ctx.string("data_root").trim().into(),
        default_network_opts: BTreeMap::from([("bridge".into(), BTreeMap::from([(HOST_BINDING_OPTION.into(), PUBLISHED_ADDRESS.into())]))]),
        ip: PUBLISHED_ADDRESS.into(),
        live_restore: true,
        log_driver: "json-file".into(),
        log_opts: BTreeMap::from([("max-size".into(), size.into()), ("max-file".into(), LOG_FILES.into())]),
    };

    let mut content = gocompat::json::marshal_indent(&daemon, "", "  ");
    content.push(b'\n');

    content
}

fn repository(release: &str) -> String {
    format!("deb [arch={} signed-by={KEYRING_PATH}] https://download.docker.com/linux/ubuntu {release} stable\n", go_arch())
}

/// runtime.GOARCH of the binary, as Docker's repository names it.
fn go_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" }
}
