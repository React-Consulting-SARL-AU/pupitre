use std::collections::BTreeMap;

use contract::{Login, Manifest, ServiceState};
use gocompat::json::{self, nullable};
use i18n::t;
use modules::{Account, Context, Outcome, Result, Status};
use runtime::{home_path, shell};
use serde::Deserialize;
use sys::user::{self, Input};
use sys::{Command, apt, env, exec, file};

use super::manifest::manifest;
use crate::answered;

pub(super) const PKG: &str = "gh";

const KEY_URL: &str = "https://cli.github.com/packages/githubcli-archive-keyring.gpg";
const KEYRING_DIR: &str = "/etc/apt/keyrings";
pub(super) const KEYRING_PATH: &str = "/etc/apt/keyrings/githubcli.gpg";
pub(super) const SOURCE_PATH: &str = "/etc/apt/sources.list.d/github-cli.list";

const SSH_DIR: &str = home_path!("/.ssh");
pub(super) const KEY_PATH: &str = home_path!("/.ssh/id_ed25519");
pub(super) const HOSTS_PATH: &str = home_path!("/.config/gh/hosts.yml");

const HELPER: &str = "!gh auth git-credential";
pub(super) const HELPER_KEY: &str = "credential.https://github.com.helper";
pub(super) const ENV_KEY: &str = "GITHUB_TOKEN";
const DEFAULT_TAG: &str = "pupitre";

const HOST: &str = "github.com";

pub(super) fn source_line() -> String {
    let arch = gocompat::goarch();

    format!("deb [arch={arch} signed-by={KEYRING_PATH}] https://cli.github.com/packages stable main\n")
}

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !apt::installed(ctx, PKG) {
            return Ok(Status::default());
        }

        let version = apt::version(ctx, PKG)?;
        let stored = env::get(ctx, ENV_KEY)?.is_some();

        Ok(Status { installed: true, version, configured: stored, ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("install-gh", || {
            if apt::installed(ctx, PKG) {
                return Ok(Outcome::Skipped);
            }

            add_repository(ctx)?;
            apt::install(ctx, &[PKG])?;

            Ok(Outcome::Done)
        })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let rotated = store_token(ctx)?;

        authenticate(ctx, rotated)?;
        setup_git_credentials(ctx)?;
        create_key(ctx)?;

        register_key(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-gh", || Ok(if apt::upgrade(ctx, PKG)? { Outcome::Done } else { Outcome::Skipped }))?;

        self.configure(ctx)
    }

    /// The SSH keys are the client's and outlive the module; the token's copies in hosts.yml and the git helper do not.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        ctx.step("sign-out-gh", || {
            if !apt::installed(ctx, PKG) || !file::exists(ctx, HOSTS_PATH) {
                return Ok(Outcome::Skipped);
            }

            if let Err(error) = user::run(ctx, shell::USER, &["gh", "auth", "logout", "--hostname", HOST]) {
                ctx.warn(&t!("warn.github.logout.failed", HOSTS_PATH, error.to_string()));

                file::remove(ctx, HOSTS_PATH)?;
            }

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-git-credentials", || {
            match user::run(ctx, shell::USER, &["git", "config", "--global", "--get", HELPER_KEY]) {
                Ok(out) if !out.trim().is_empty() => {}
                _ => return Ok(Outcome::Skipped),
            }

            user::run(ctx, shell::USER, &["git", "config", "--global", "--unset-all", HELPER_KEY])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-gh", || {
            if !apt::installed(ctx, PKG) {
                return Ok(Outcome::Skipped);
            }

            apt::remove(ctx, &[PKG])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("forget-token", || Ok(if env::unset(ctx, ENV_KEY)? { Outcome::Done } else { Outcome::Skipped }))
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Stopped };

        if status.configured {
            status.credentials = BTreeMap::from([(t!("module.tool.github.token.label"), ENV_KEY.to_string())]);
        }

        Ok(status)
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }
}

/// GitHub's key is already a keyring, so it is not dearmoured.
fn add_repository(ctx: &Context) -> Result<()> {
    if !file::exists(ctx, KEYRING_PATH) {
        ctx.sys().mkdir_all(KEYRING_DIR, 0o755)?;
        apt::download_key(ctx, KEY_URL, KEYRING_PATH)?;
        exec(ctx, Command::new(&["chmod", "0644", KEYRING_PATH]))?;
    }

    let line = source_line();
    if !file::same(ctx, SOURCE_PATH, line.as_bytes()) {
        file::write_atomic(ctx, SOURCE_PATH, line.as_bytes(), 0o644)?;
    }

    apt::refresh_added(ctx, SOURCE_PATH, &[KEYRING_PATH])?;

    Ok(())
}

fn store_token(ctx: &Context) -> Result<bool> {
    let mut rotated = false;

    ctx.step("store-token", || {
        rotated = env::set(ctx, ENV_KEY, &ctx.secret("token"))?;

        Ok(if rotated { Outcome::Done } else { Outcome::Skipped })
    })?;

    Ok(rotated)
}

/// The token goes on stdin, never on an argv; gh keeps the token it signed in with, so a rotated one signs in again.
fn authenticate(ctx: &Context, rotated: bool) -> Result<()> {
    ctx.step("authenticate-gh", || {
        if !rotated && !account_login(ctx).is_empty() {
            return Ok(Outcome::Skipped);
        }

        let input = Input { stdin: format!("{}\n", ctx.secret("token")).into_bytes(), ..Input::default() };
        user::run_with(ctx, shell::USER, input, &["gh", "auth", "login", "--with-token"])?;

        Ok(Outcome::Done)
    })
}

fn setup_git_credentials(ctx: &Context) -> Result<()> {
    ctx.step("setup-git-credentials", || {
        if let Ok(out) = user::run(ctx, shell::USER, &["git", "config", "--global", "--get", HELPER_KEY])
            && out.trim() == HELPER
        {
            return Ok(Outcome::Skipped);
        }

        user::run(ctx, shell::USER, &["gh", "auth", "setup-git"])?;

        Ok(Outcome::Done)
    })
}

fn create_key(ctx: &Context) -> Result<()> {
    ctx.step("create-ssh-key", || {
        if file::exists(ctx, KEY_PATH) {
            return Ok(Outcome::Skipped);
        }

        ctx.sys().mkdir_all(SSH_DIR, 0o700)?;
        file::chown(ctx, SSH_DIR, shell::USER, shell::USER)?;
        user::run(ctx, shell::USER, &["ssh-keygen", "-t", "ed25519", "-N", "", "-C", &hostname(ctx), "-f", KEY_PATH])?;

        Ok(Outcome::Done)
    })
}

fn register_key(ctx: &Context) -> Result<()> {
    ctx.step("register-ssh-key", || {
        let title = hostname(ctx);

        if let Ok(listed) = user::run(ctx, shell::USER, &["gh", "ssh-key", "list"])
            && listed.contains(&title)
        {
            return Ok(Outcome::Skipped);
        }

        let public = format!("{KEY_PATH}.pub");
        if user::run(ctx, shell::USER, &["gh", "ssh-key", "add", &public, "--title", &title]).is_err() {
            ctx.warn(&t!("warn.github.key.refused"));
        }

        Ok(Outcome::Done)
    })
}

#[derive(Default, Deserialize)]
struct AuthStatus {
    #[serde(default, deserialize_with = "nullable")]
    hosts: BTreeMap<String, Option<Vec<Option<HostAccount>>>>,
}

#[derive(Clone, Default, Deserialize)]
struct HostAccount {
    #[serde(default, deserialize_with = "nullable")]
    state: String,
    #[serde(default, deserialize_with = "nullable")]
    login: String,
    #[serde(default, deserialize_with = "nullable")]
    error: String,
}

impl Account for Module {
    /// --active keeps the account the clones use; the JSON is printed whether signed in or not.
    fn login(&self, ctx: &Context) -> Option<Login> {
        let (out, _) = answered(login::ask(ctx, &[], &["gh", "auth", "status", "--active", "--json", "hosts"]));

        let Ok(status) = json::unmarshal::<Option<AuthStatus>>(out.stdout.as_bytes()) else {
            return login::unknown(&t!("login.unanswered", "gh", "gh auth status"));
        };

        let status = status.unwrap_or_default();

        let Some(active) = status.hosts.get(HOST).and_then(|accounts| accounts.as_ref()?.first()) else {
            return login::signed_out(&t!("login.github.fix"));
        };

        let active = active.clone().unwrap_or_default();

        if active.state == "success" {
            return login::signed_in(&active.login);
        }

        if active.error.contains("401") {
            return login::signed_out(&t!("login.github.fix"));
        }

        login::unknown(&t!("login.unanswered", "gh", "gh auth status"))
    }
}

/// gh api answers only when the token actually opens the account.
fn account_login(ctx: &Context) -> String {
    user::run(ctx, shell::USER, &["gh", "api", "user", "--jq", ".login"]).map(|out| out.trim().to_string()).unwrap_or_default()
}

fn hostname(ctx: &Context) -> String {
    match exec(ctx, Command::new(&["hostname", "-s"])) {
        Ok(out) if !out.stdout.trim().is_empty() => out.stdout.trim().to_string(),
        _ => DEFAULT_TAG.to_string(),
    }
}
