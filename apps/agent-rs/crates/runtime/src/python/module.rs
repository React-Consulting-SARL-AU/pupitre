use contract::{Manifest, ServiceState};
use modules::{Context, Outcome, Result, Status};

use super::ID;
use super::manifest::manifest;
use crate::mise;
use crate::shell::{self, LOCAL_BIN, MISE_SHIMS};

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !mise::present(ctx) {
            return Ok(Status::default());
        }

        let held = mise::PYTHON.held(ctx);
        if held.is_empty() {
            return Ok(Status::default());
        }

        Ok(Status { installed: true, configured: shell::has_block(ctx, ID), version: describe(ctx), versions: held, ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        mise::ensure(ctx)?;
        mise::add(ctx, "install-uv", "uv", mise::LATEST)?;
        mise::PYTHON.install(ctx)?;

        Ok(())
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        shell::ensure_block(ctx, "write-shell-env", ID, block().as_bytes())
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        mise::PYTHON.upgrade(ctx)?;

        ctx.step("upgrade-uv", || {
            let before = uv(ctx);

            mise::upgrade(ctx, &["uv"])?;

            if uv(ctx) == before {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        self.configure(ctx)
    }

    /// The virtualenvs and the uv cache belong to the client's projects; only what this module installed goes.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        shell::remove_block(ctx, "remove-shell-env", ID)?;
        mise::remove(ctx, "remove-uv", "uv")?;

        mise::PYTHON.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Unknown };

        Ok(status)
    }
}

fn uv(ctx: &Context) -> String {
    mise::installed(ctx).remove("uv").unwrap_or_default()
}

fn describe(ctx: &Context) -> String {
    let mut parts = vec![mise::PYTHON.describe(ctx)];

    let uv = uv(ctx);
    if !uv.is_empty() {
        parts.push(format!("uv {uv}"));
    }

    parts.join(" · ")
}

/// uv resolves against the interpreter mise already put on PATH instead of downloading a second one of its own.
fn block() -> String {
    shell::path_lines(&[LOCAL_BIN, MISE_SHIMS]) + "export UV_PYTHON_PREFERENCE=system\n"
}
