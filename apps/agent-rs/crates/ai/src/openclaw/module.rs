use contract::Manifest;
use i18n::t;
use modules::{Context, Outcome, Result, Status};
use runtime::mise;
use sys::{file, systemd};

use super::manifest::manifest;
use crate::agents::{self, HOME, Target, USER};
use crate::gateway::Gateway;
use crate::{providers, running};

pub const PROGRAM: &str = "openclaw";
pub const UNIT: &str = "pupitre-openclaw";

pub const PORT: i64 = 18789;

pub(super) const CLI: mise::Cli = mise::Cli { tool: "npm:openclaw", program: PROGRAM };
pub(super) const CONFIG_DIR: &str = "/home/dev/.openclaw";
pub(super) const ENV_PATH: &str = "/home/dev/.openclaw/providers.env";
pub(super) const CONFIG_PATH: &str = "/home/dev/.openclaw/openclaw.json";
pub(super) const UNIT_PATH: &str = "/etc/systemd/system/pupitre-openclaw.service";

/// The least the gateway starts on; openclaw onboard extends it, and an existing file is never touched.
const SEED_CONFIG: &str = "{\"gateway\":{\"mode\":\"local\",\"port\":18789,\"bind\":\"loopback\"}}\n";

/// The gateway reads unprefixed vendor names; the prefix only keeps them apart in /etc/pupitre/env.
pub(super) const ENV_PREFIX: &str = "OPENCLAW_";

/// OpenClaw refuses an older Node at start; checking first saves mise a minute installing it for nothing.
const NODE_FLOORS: [(i64, i64); 2] = [(24, 16), (26, 1)];

const GATEWAY: Gateway = Gateway { unit: UNIT, unit_path: UNIT_PATH, env_path: ENV_PATH };

fn unit_content() -> String {
    format!(
        "[Unit]
Description=OpenClaw gateway
After=network-online.target

[Service]
Type=simple
User={USER}
WorkingDirectory={HOME}
EnvironmentFile={ENV_PATH}
Environment=PATH={}:/usr/local/bin:/usr/bin:/bin
ExecStart={} gateway --port 18789
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
",
        mise::SHIMS_DIR,
        CLI.path()
    )
}

/// OpenClaw writes its own AGENTS.md in its workspace, so it only gets the skills.
fn target() -> Target {
    Target { config_dir: CONFIG_DIR.into(), skills: true, ..Target::default() }
}

fn owned(key: &str) -> bool {
    key.starts_with(ENV_PREFIX)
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

        Ok(Status {
            installed: true,
            configured: file::exists(ctx, ENV_PATH) && agents::configured(ctx, &target()),
            version: CLI.version(ctx),
            ..Status::default()
        })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("check-node", || {
            if CLI.present(ctx) {
                return Ok(Outcome::Skipped);
            }

            let installed = mise::default(ctx, "node");
            if !node_supported(&installed) {
                return Err(t!("modules.openclaw.node_too_old", installed).into());
            }

            Ok(Outcome::Done)
        })?;

        CLI.install(ctx)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let found = providers::parse(&ctx.secret_list("providers"));

        let rewritten = providers::write_step(ctx, &providers::render(&found, ""), CONFIG_DIR, ENV_PATH, USER)?;
        providers::store_step(ctx, ENV_PREFIX, &found)?;
        seed(ctx)?;
        agents::deploy(ctx, &target())?;

        GATEWAY.service(ctx, ctx.bool("always_on"), unit_content().as_bytes(), rewritten)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        CLI.upgrade(ctx)?;

        self.configure(ctx)
    }

    /// The client's workspace, sessions and channels stay under ~/.openclaw.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        GATEWAY.disable(ctx)?;
        CLI.remove(ctx)?;
        GATEWAY.remove_providers(ctx)?;
        GATEWAY.forget_providers(ctx, owned)?;

        agents::forget(ctx, &target())
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = running(self.check(ctx)?);

        if file::exists(ctx, UNIT_PATH) {
            status.state = systemd::state(ctx, UNIT);
            status.unit = UNIT.into();
            status.port = PORT;
        }

        Ok(status)
    }
}

pub(super) fn node_supported(version: &str) -> bool {
    let parts: Vec<&str> = version.strip_prefix('v').unwrap_or(version).split('.').collect();
    if parts.len() < 2 {
        return false;
    }

    let (Some(major), Some(minor)) = (atoi(parts[0]), atoi(parts[1])) else {
        return false;
    };

    match NODE_FLOORS.iter().find(|(gated, _)| *gated == major) {
        Some((_, floor)) => minor >= *floor,
        None => major > 26,
    }
}

/// Go's strconv.Atoi: an optional sign, then ASCII digits only.
fn atoi(text: &str) -> Option<i64> {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    text.parse().ok()
}

fn seed(ctx: &Context) -> Result<()> {
    ctx.step("seed-config", || {
        if file::exists(ctx, CONFIG_PATH) {
            return Ok(Outcome::Skipped);
        }

        file::write_atomic(ctx, CONFIG_PATH, SEED_CONFIG.as_bytes(), 0o600)?;
        file::chown(ctx, CONFIG_PATH, USER, USER)?;

        Ok(Outcome::Done)
    })
}
