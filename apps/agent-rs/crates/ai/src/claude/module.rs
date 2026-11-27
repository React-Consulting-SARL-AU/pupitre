use contract::{Login, Manifest};
use gocompat::json::{self, nullable};
use i18n::t;
use modules::{Account, Context, Result, Status};
use serde::Deserialize;

use super::manifest::manifest;
use super::native::{BIN_PATH, install_cli, installed_version, remove_cli, upgrade_cli};
use crate::agents::{self, Target};
use crate::{answered, running};

pub const PROGRAM: &str = "claude";

pub(super) const CONFIG_DIR: &str = "/home/dev/.claude";

pub fn target() -> Target {
    Target {
        config_dir: CONFIG_DIR.into(),
        context_file: "CLAUDE.md",
        skills: true,
        subagents: true,
        mcp: Some(agents::claude_mcp(BIN_PATH)),
    }
}

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        let version = installed_version(ctx);
        if version.is_empty() {
            return Ok(Status::default());
        }

        Ok(Status { installed: true, configured: agents::configured(ctx, &target()), version, ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        install_cli(ctx)
    }

    /// No sign-in step: Claude Code prints its own connection URL on first launch.
    fn configure(&self, ctx: &Context) -> Result<()> {
        agents::deploy(ctx, &target())
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        upgrade_cli(ctx)?;

        self.configure(ctx)
    }

    /// Conversations, credentials and the client's own skills stay; only the CLI, our server and our context go.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        agents::unregister(ctx, &target())?;
        remove_cli(ctx)?;

        agents::forget(ctx, &target())
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        Ok(running(self.check(ctx)?))
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }

    fn refreshed_on_start(&self) -> bool {
        true
    }
}

#[derive(Default, Deserialize)]
struct AuthStatus {
    #[serde(rename = "loggedIn", default, deserialize_with = "nullable")]
    logged_in: bool,
    #[serde(default, deserialize_with = "nullable")]
    email: String,
    #[serde(rename = "orgName", default, deserialize_with = "nullable")]
    org_name: String,
}

impl Account for Module {
    /// claude auth status only reads ~/.claude and never reaches Anthropic.
    fn login(&self, ctx: &Context) -> Option<Login> {
        let (out, _) = answered(login::ask(ctx, &[], &[PROGRAM, "auth", "status"]));

        let Ok(status) = json::unmarshal::<Option<AuthStatus>>(out.stdout.as_bytes()) else {
            return login::unknown(&t!("login.unanswered", "Claude Code", format!("{PROGRAM} auth status")));
        };

        let status = status.unwrap_or_default();

        if !status.logged_in {
            return login::signed_out(&t!("login.claude.fix"));
        }

        if !status.email.is_empty() {
            return login::signed_in(&status.email);
        }

        login::signed_in(&status.org_name)
    }
}
