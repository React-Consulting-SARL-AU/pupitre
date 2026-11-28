use std::collections::BTreeMap;

use contract::{Login, Manifest, ServiceState};
use i18n::t;
use modules::{Account, Context, Result, Status};
use runtime::mise;
use sys::env;

use super::manifest::manifest;
use crate::{answered, token};

pub const PROGRAM: &str = "vercel";

pub(super) const TOOL: &str = "npm:vercel";

/// The CLI reads it on its own, so no vercel login is needed once it is in the shell.
pub(super) const TOKEN_KEY: &str = "VERCEL_TOKEN";

const CLI: mise::Cli = mise::Cli { tool: TOOL, program: PROGRAM };

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !CLI.present(ctx) {
            return Ok(Status::default());
        }

        let stored = env::get(ctx, TOKEN_KEY)?.is_some();

        Ok(Status { installed: true, configured: stored, version: CLI.version(ctx), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        CLI.install(ctx)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        token::store(ctx, "store-token", TOKEN_KEY, &ctx.secret("token"))?;

        token::export(ctx, "export-token", TOKEN_KEY, &ctx.secret("token"))
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        CLI.upgrade(ctx)?;

        self.configure(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        CLI.remove(ctx)?;

        token::forget(ctx, "forget-token", &[TOKEN_KEY])
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Stopped };
        status.credentials = BTreeMap::from([(t!("module.tool.vercel.token.label"), TOKEN_KEY.to_string())]);

        Ok(status)
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }
}

impl Account for Module {
    fn login(&self, ctx: &Context) -> Option<Login> {
        let held = token::held(ctx, TOKEN_KEY);
        if held.is_empty() {
            return login::signed_out(&t!("login.token.absent", "Vercel"));
        }

        let (out, ok) = answered(login::ask(ctx, &[format!("{TOKEN_KEY}={held}")], &[PROGRAM, "whoami"]));

        let name = last_line(&out.stdout);
        if !ok || name.is_empty() {
            return login::unknown(&t!("login.token.refused", "Vercel"));
        }

        login::signed_in(name)
    }
}

fn last_line(output: &str) -> &str {
    let last = output.trim().rsplit('\n').next().unwrap_or_default();

    last.trim().strip_prefix('>').unwrap_or(last.trim()).trim()
}
