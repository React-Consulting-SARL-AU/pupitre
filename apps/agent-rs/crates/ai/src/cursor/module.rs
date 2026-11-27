use contract::{Login, Manifest};
use gocompat::json::{self, nullable};
use i18n::t;
use modules::{Account, Context, Result, Status};
use runtime::shell::{self, LOCAL_BIN};
use serde::Deserialize;

use super::ID;
use super::manifest::manifest;
use super::native::{install_cli, installed_version, remove_cli, upgrade_cli};
use crate::agents::{self, Target};
use crate::{answered, running};

/// Unambiguous in a process list, where the other linked name, `agent`, could be anything.
pub const PROGRAM: &str = "cursor-agent";

pub(super) const CONFIG_DIR: &str = "/home/dev/.cursor";

fn target() -> Target {
    Target { config_dir: CONFIG_DIR.into(), skills: true, ..Target::default() }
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

        Ok(Status {
            installed: true,
            configured: shell::has_block(ctx, ID) && agents::configured(ctx, &target()),
            version,
            ..Status::default()
        })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        install_cli(ctx)
    }

    /// ~/.local/bin reaches PATH only through a runtime module, so this one adds it for a machine without any.
    fn configure(&self, ctx: &Context) -> Result<()> {
        shell::ensure_block(ctx, "write-shell-env", ID, shell::path_lines(&[LOCAL_BIN]).as_bytes())?;

        agents::deploy(ctx, &target())
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        upgrade_cli(ctx)?;

        self.configure(ctx)
    }

    /// Conversations, credentials and the client's own skills stay under ~/.cursor; only the CLI goes.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        remove_cli(ctx)?;
        shell::remove_block(ctx, "remove-shell-env", ID)?;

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
    #[serde(rename = "isAuthenticated", default, deserialize_with = "nullable")]
    authenticated: bool,
    #[serde(rename = "userInfo", default, deserialize_with = "nullable")]
    user_info: UserInfo,
}

#[derive(Default, Deserialize)]
struct UserInfo {
    #[serde(default, deserialize_with = "nullable")]
    email: String,
}

impl Account for Module {
    fn login(&self, ctx: &Context) -> Option<Login> {
        let (out, _) = answered(login::ask(ctx, &[], &[PROGRAM, "status", "--format", "json"]));

        let Ok(status) = json::unmarshal::<Option<AuthStatus>>(out.stdout.as_bytes()) else {
            return login::unknown(&t!("login.unanswered", "Cursor CLI", format!("{PROGRAM} status")));
        };

        let status = status.unwrap_or_default();
        if !status.authenticated {
            return login::signed_out(&t!("login.cursor.fix"));
        }

        login::signed_in(&status.user_info.email)
    }
}
