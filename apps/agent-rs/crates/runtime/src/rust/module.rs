use contract::{Manifest, ServiceState};
use modules::{Context, Result, Status};

use super::ID;
use super::manifest::manifest;
use crate::mise;
use crate::shell::{self, LOCAL_BIN, MISE_SHIMS};

/// Only cargo install output lands here; rustup's toolchains answer through mise's shims.
const CARGO_BIN: &str = "$HOME/.cargo/bin";

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !mise::present(ctx) {
            return Ok(Status::default());
        }

        let held = mise::RUST.held(ctx);
        if held.is_empty() {
            return Ok(Status::default());
        }

        Ok(Status {
            installed: true,
            configured: shell::has_block(ctx, ID),
            version: mise::RUST.describe(ctx),
            versions: held,
            ..Status::default()
        })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        mise::ensure(ctx)?;
        mise::RUST.install(ctx)?;

        Ok(())
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        shell::ensure_block(ctx, "write-shell-env", ID, block().as_bytes())
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        mise::RUST.upgrade(ctx)?;

        self.configure(ctx)
    }

    /// The registry cache and whatever cargo install built under ~/.cargo are the client's work, not ours.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        shell::remove_block(ctx, "remove-shell-env", ID)?;

        mise::RUST.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Unknown };

        Ok(status)
    }
}

fn block() -> String {
    shell::path_lines(&[LOCAL_BIN, MISE_SHIMS, CARGO_BIN])
}
