use contract::{Manifest, ServiceState};
use modules::{Context, Result, Status};

use super::ID;
use super::manifest::manifest;
use crate::mise;
use crate::shell::{self, LOCAL_BIN, MISE_SHIMS};

const DEFAULT_GOPATH: &str = "$HOME/go";

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !mise::present(ctx) {
            return Ok(Status::default());
        }

        let held = mise::GO.held(ctx);
        if held.is_empty() {
            return Ok(Status::default());
        }

        Ok(Status {
            installed: true,
            configured: shell::has_block(ctx, ID),
            version: mise::GO.describe(ctx),
            versions: held,
            ..Status::default()
        })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        mise::ensure(ctx)?;
        mise::GO.install(ctx)?;

        Ok(())
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        shell::ensure_block(ctx, "write-shell-env", ID, block(&gopath(ctx)).as_bytes())
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        mise::GO.upgrade(ctx)?;

        self.configure(ctx)
    }

    /// The module cache and whatever go install put in GOPATH/bin are the client's work, not ours.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        shell::remove_block(ctx, "remove-shell-env", ID)?;

        mise::GO.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Unknown };

        Ok(status)
    }
}

fn gopath(ctx: &Context) -> String {
    let chosen = ctx.string("gopath");
    let chosen = chosen.trim();

    if chosen.is_empty() { DEFAULT_GOPATH.into() } else { chosen.into() }
}

fn block(path: &str) -> String {
    shell::export("GOPATH", path) + &shell::path_lines(&[LOCAL_BIN, MISE_SHIMS, &format!("{path}/bin")])
}
