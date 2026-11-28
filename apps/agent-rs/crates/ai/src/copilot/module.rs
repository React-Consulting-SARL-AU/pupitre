use contract::Manifest;
use modules::{Context, Result, Status};
use runtime::mise;

use super::manifest::manifest;
use crate::agents::Target;
use crate::npm::NpmAgent;

pub const PROGRAM: &str = "copilot";

pub(super) const CLI: mise::Cli = mise::Cli { tool: "npm:@github/copilot", program: PROGRAM };
pub(super) const CONFIG_DIR: &str = "/home/dev/.copilot";

const AGENT: NpmAgent = NpmAgent { cli: CLI, target };

fn target() -> Target {
    Target { config_dir: CONFIG_DIR.into(), context_file: "copilot-instructions.md", skills: true, ..Target::default() }
}

pub struct Module;

/// No account: copilot cannot say who holds the session without spending a request.
impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        AGENT.check(ctx)
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        AGENT.install(ctx)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        AGENT.configure(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        AGENT.upgrade(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        AGENT.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        AGENT.status(ctx)
    }

    fn refreshed_on_start(&self) -> bool {
        true
    }
}
