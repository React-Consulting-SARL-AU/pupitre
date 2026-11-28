use std::sync::LazyLock;

use contract::{Login, Manifest};
use i18n::t;
use modules::{Account, Context, Result, Status};
use regex::Regex;
use runtime::shell::{self, LOCAL_BIN};

use super::ID;
use super::manifest::manifest;
use super::native::{install_cli, installed_version, remove_cli, upgrade_cli};
use crate::agents::{self, Target};
use crate::{answered, running};

pub const PROGRAM: &str = "opencode";

pub(super) const CONFIG_DIR: &str = "/home/dev/.config/opencode";

static ANSI: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"\x1b\[[0-9;]*[A-Za-z]"));
static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^(.+?) (oauth|api|wellknown)$"));
static TALLY: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^(\d+) credentials?$"));

fn target() -> Target {
    Target { config_dir: CONFIG_DIR.into(), context_file: "AGENTS.md", skills: true, ..Target::default() }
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

    /// Credentials, sessions and the client's own ~/.config/opencode files stay; only the binary and our context go.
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

impl Account for Module {
    /// opencode auth list never reaches a provider; any credential it lists counts as signed in.
    fn login(&self, ctx: &Context) -> Option<Login> {
        let (out, _) = answered(login::ask(ctx, &[], &[PROGRAM, "auth", "list"]));

        let Some((providers, count)) = read_credentials(&out.stdout) else {
            return login::unknown(&t!("login.unanswered", "OpenCode", format!("{PROGRAM} auth list")));
        };

        if count == 0 {
            return login::signed_out(&t!("login.opencode.fix"));
        }

        login::signed_in(&providers.join(", "))
    }
}

/// None when no tally line was printed: the answer is not one opencode gave.
fn read_credentials(output: &str) -> Option<(Vec<String>, i64)> {
    let mut providers = Vec::new();
    let mut count = None;

    for raw in output.split('\n') {
        let line = plain(raw);

        if let Some(found) = TALLY.captures(&line) {
            count = Some(found[1].parse().unwrap_or(i64::MAX));

            continue;
        }

        if let Some(found) = CREDENTIAL.captures(&line)
            && count.is_none()
        {
            providers.push(found[1].to_string());
        }
    }

    count.map(|count| (providers, count))
}

/// Strips the ANSI colours and the box-drawing prefix opencode prints around each line.
fn plain(line: &str) -> String {
    let stripped = ANSI.replace_all(line, "");

    stripped.trim().trim_start_matches(|letter: char| !letter.is_alphabetic() && !letter.is_numeric()).to_string()
}
