use modules::{Context, Result, Status};
use runtime::mise;

use crate::agents::{self, Target};
use crate::running;

/// An agent CLI that mise installs from npm, with Pupitre's context beside it.
pub(crate) struct NpmAgent {
    pub cli: mise::Cli,
    pub target: fn() -> Target,
}

impl NpmAgent {
    pub fn check(&self, ctx: &Context) -> Result<Status> {
        if !self.cli.present(ctx) {
            return Ok(Status::default());
        }

        Ok(Status {
            installed: true,
            configured: agents::configured(ctx, &(self.target)()),
            version: self.cli.version(ctx),
            ..Status::default()
        })
    }

    pub fn install(&self, ctx: &Context) -> Result<()> {
        self.cli.install(ctx)
    }

    /// No sign-in step: each CLI prints its own connection URL on first launch.
    pub fn configure(&self, ctx: &Context) -> Result<()> {
        agents::deploy(ctx, &(self.target)())
    }

    pub fn upgrade(&self, ctx: &Context) -> Result<()> {
        self.cli.upgrade(ctx)?;

        self.configure(ctx)
    }

    /// Conversations, credentials and the client's own skills stay; only the CLI, our server and our context go.
    pub fn uninstall(&self, ctx: &Context) -> Result<()> {
        let target = (self.target)();

        agents::unregister(ctx, &target)?;
        self.cli.remove(ctx)?;

        agents::forget(ctx, &target)
    }

    pub fn status(&self, ctx: &Context) -> Result<Status> {
        Ok(running(self.check(ctx)?))
    }
}
