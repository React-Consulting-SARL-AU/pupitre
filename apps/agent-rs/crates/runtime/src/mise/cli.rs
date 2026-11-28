use modules::{Context, Outcome, Result};

use super::{LATEST, SHIMS_DIR, add, ensure, installed, present, remove, upgrade};

/// mise's npm and pypi backends let a CLI install, pin and upgrade like a runtime, onto a shim already on PATH.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cli {
    pub tool: &'static str,
    pub program: &'static str,
}

impl Cli {
    pub fn path(&self) -> String {
        format!("{SHIMS_DIR}/{}", self.program)
    }

    pub fn present(&self, ctx: &Context) -> bool {
        present(ctx) && installed(ctx).get(self.tool).is_some_and(|version| !version.is_empty())
    }

    pub fn version(&self, ctx: &Context) -> String {
        match installed(ctx).remove(self.tool) {
            Some(version) if version != LATEST => version,
            _ => String::new(),
        }
    }

    pub fn install(&self, ctx: &Context) -> Result<()> {
        ensure(ctx)?;
        add(ctx, "install-cli", self.tool, LATEST)?;

        Ok(())
    }

    pub fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-cli", || {
            let before = installed(ctx).remove(self.tool).unwrap_or_default();
            if before.is_empty() {
                return Ok(Outcome::Skipped);
            }

            upgrade(ctx, &[self.tool])?;

            if installed(ctx).get(self.tool).is_some_and(|after| *after == before) {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })
    }

    pub fn remove(&self, ctx: &Context) -> Result<()> {
        remove(ctx, "remove-cli", self.tool)
    }
}
