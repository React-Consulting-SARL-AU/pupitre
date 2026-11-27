use std::collections::BTreeMap;

use contract::{Login, Manifest, ServiceState};
use gocompat::json::{self, nullable};
use i18n::t;
use modules::{Account, Context, Outcome, Result, Status};
use runtime::shell;
use serde::Deserialize;
use sys::user::{self, Input};
use sys::{apt, env, file};

use super::manifest::manifest;
use crate::token;

pub(super) const PKG: &str = "1password-cli";
pub(super) const PROGRAM: &str = "op";

const KEY_URL: &str = "https://downloads.1password.com/linux/keys/1password.asc";
pub(super) const KEYRING_PATH: &str = "/usr/share/keyrings/1password.gpg";
pub(super) const SOURCE_PATH: &str = "/etc/apt/sources.list.d/1password.list";

pub(super) const ENV_KEY: &str = "OP_SERVICE_ACCOUNT_TOKEN";

pub(super) fn source_line() -> String {
    let arch = gocompat::goarch();

    format!("deb [arch={arch} signed-by={KEYRING_PATH}] https://downloads.1password.com/linux/debian/{arch} stable main\n")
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
        ctx.step("install-op", || {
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

        export_token(ctx)?;

        verify_account(ctx, rotated)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-op", || Ok(if apt::upgrade(ctx, PKG)? { Outcome::Done } else { Outcome::Skipped }))?;

        self.configure(ctx)
    }

    /// The .env.local files produced belong to the projects and stay.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        ctx.step("remove-op", || {
            if !apt::installed(ctx, PKG) {
                return Ok(Outcome::Skipped);
            }

            apt::remove(ctx, &[PKG])?;

            Ok(Outcome::Done)
        })?;

        token::forget(ctx, "forget-token", &[ENV_KEY])
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Stopped };

        if status.configured {
            status.credentials = BTreeMap::from([(t!("module.tool.1password.service_account_token.label"), ENV_KEY.to_string())]);
        }

        Ok(status)
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }
}

fn add_repository(ctx: &Context) -> Result<()> {
    if !file::exists(ctx, KEYRING_PATH) {
        apt::dearmor_key(ctx, KEY_URL, KEYRING_PATH)?;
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
        rotated = env::set(ctx, ENV_KEY, &ctx.secret("service_account_token"))?;

        Ok(if rotated { Outcome::Done } else { Outcome::Skipped })
    })?;

    Ok(rotated)
}

/// op reads only OP_SERVICE_ACCOUNT_TOKEN: without it in the dev shell, `op whoami` in a terminal finds no account.
fn export_token(ctx: &Context) -> Result<()> {
    token::export(ctx, "export-token", ENV_KEY, &ctx.secret("service_account_token"))
}

/// A token that opens no vault would fail project.env much later, far from its cause; only a new token is worth the round trip.
fn verify_account(ctx: &Context, rotated: bool) -> Result<()> {
    ctx.step("verify-service-account", || {
        if !rotated {
            return Ok(Outcome::Skipped);
        }

        let input = Input { env: environment(&service_token(ctx)), ..Input::default() };
        if user::run_with(ctx, shell::USER, input, &[PROGRAM, "vault", "list", "--format=json"]).is_err() {
            ctx.warn(&t!("warn.onepassword.vault.none"));
        }

        Ok(Outcome::Done)
    })
}

pub(super) fn installed(ctx: &Context) -> bool {
    apt::installed(ctx, PKG)
}

pub(super) fn service_token(ctx: &Context) -> String {
    let secret = ctx.secret("service_account_token");
    if !secret.is_empty() {
        return secret;
    }

    token::held(ctx, ENV_KEY)
}

pub(super) fn environment(token: &str) -> Vec<String> {
    if token.is_empty() {
        return Vec::new();
    }

    vec![format!("{ENV_KEY}={token}")]
}

#[derive(Default, Deserialize)]
struct Who {
    #[serde(default, deserialize_with = "nullable")]
    url: String,
    #[serde(default, deserialize_with = "nullable")]
    email: String,
}

impl Account for Module {
    /// A service account carries no email, so the account URL stands for it.
    fn login(&self, ctx: &Context) -> Option<Login> {
        let token = service_token(ctx);
        if token.is_empty() {
            return login::signed_out(&t!("login.token.absent", "1Password"));
        }

        let who = login::ask(ctx, &environment(&token), &[PROGRAM, "whoami", "--format=json"])
            .ok()
            .and_then(|out| json::unmarshal::<Option<Who>>(out.stdout.as_bytes()).ok());

        let Some(who) = who else {
            return login::unknown(&t!("login.token.refused", "1Password"));
        };

        let who = who.unwrap_or_default();

        if !who.email.is_empty() {
            return login::signed_in(&who.email);
        }

        login::signed_in(who.url.strip_prefix("https://").unwrap_or(&who.url))
    }
}
