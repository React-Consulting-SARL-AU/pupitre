use std::collections::BTreeMap;

use contract::Manifest;
use modules::{Context, Result, Status};
use runtime::mise;
use sys::{env, file, systemd};

use super::manifest::manifest;
use crate::agents::{self, PROJECTS_DIR, Target, USER};
use crate::gateway::Gateway;
use crate::{providers, running};

pub const PROGRAM: &str = "hermes";
pub const UNIT: &str = "pupitre-hermes";

pub(super) const ENV_PREFIX: &str = "HERMES_";

pub(super) const CLI: mise::Cli = mise::Cli { tool: "pipx:hermes-agent", program: PROGRAM };
pub(super) const CONFIG_DIR: &str = "/home/dev/.config/hermes";
pub(super) const ENV_PATH: &str = "/home/dev/.config/hermes/providers.env";
pub(super) const UNIT_PATH: &str = "/etc/systemd/system/pupitre-hermes.service";

const GATEWAY: Gateway = Gateway { unit: UNIT, unit_path: UNIT_PATH, env_path: ENV_PATH };

fn unit_content() -> String {
    format!(
        "[Unit]
Description=Hermes Agent
After=network-online.target

[Service]
Type=simple
User={USER}
WorkingDirectory={PROJECTS_DIR}
EnvironmentFile={ENV_PATH}
ExecStart={} serve
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
",
        CLI.path()
    )
}

fn target() -> Target {
    Target { config_dir: CONFIG_DIR.into(), context_file: "AGENTS.md", skills: true, ..Target::default() }
}

/// The bare prefix is no key of ours.
fn owned(key: &str) -> bool {
    key.len() > ENV_PREFIX.len() && key.starts_with(ENV_PREFIX)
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
        CLI.install(ctx)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let found = providers::parse(&ctx.secret_list("providers"));

        let rewritten = providers::write_step(ctx, &providers::render(&found, ENV_PREFIX), CONFIG_DIR, ENV_PATH, USER)?;
        providers::store_step(ctx, ENV_PREFIX, &found)?;
        agents::deploy(ctx, &target())?;

        GATEWAY.service(ctx, ctx.bool("always_on"), unit_content().as_bytes(), rewritten)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        CLI.upgrade(ctx)?;

        self.configure(ctx)
    }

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
        }

        status.credentials = credentials(ctx);

        Ok(status)
    }
}

/// Names only: a secret value never travels in a status.
fn credentials(ctx: &Context) -> BTreeMap<String, String> {
    let Ok(keys) = env::keys(ctx) else {
        return BTreeMap::new();
    };

    keys.into_iter().filter(|key| owned(key)).map(|key| (key.clone(), key)).collect()
}
