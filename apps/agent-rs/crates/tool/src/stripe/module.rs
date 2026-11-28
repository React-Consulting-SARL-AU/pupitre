use std::collections::BTreeMap;

use contract::{Login, Manifest, ServiceState};
use gocompat::json::{self, nullable};
use i18n::t;
use modules::download::{self, GitHubRelease};
use modules::{Account, Context, Result, Status};
use serde::Deserialize;
use sys::{env, file};

use super::manifest::{ID, manifest};
use crate::token;

pub const PROGRAM: &str = "stripe";

pub const BIN_PATH: &str = "/usr/local/bin/stripe";

/// The CLI reads it on its own, so no stripe login is needed once it is in the shell.
const KEY_KEY: &str = "STRIPE_API_KEY";

pub(super) const RELEASE: GitHubRelease =
    GitHubRelease { repo: "stripe/stripe-cli", program: PROGRAM, checksums: "stripe-linux-checksums.txt", asset };

fn asset(version: &str) -> String {
    format!("{PROGRAM}_{version}_linux_{}.tar.gz", platform())
}

fn platform() -> &'static str {
    if gocompat::goarch() == "arm64" { "arm64" } else { "x86_64" }
}

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !file::exists(ctx, BIN_PATH) {
            return Ok(Status::default());
        }

        let stored = env::get(ctx, KEY_KEY)?.is_some();

        Ok(Status { installed: true, configured: stored, version: download::recorded(ctx, ID), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        RELEASE.install_step(ctx, ID, BIN_PATH)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        token::store(ctx, "store-key", KEY_KEY, &ctx.secret("api_key"))?;

        token::export(ctx, "export-key", KEY_KEY, &ctx.secret("api_key"))
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        RELEASE.upgrade_step(ctx, ID, BIN_PATH)?;

        self.configure(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        RELEASE.remove_step(ctx, ID, BIN_PATH)?;

        token::forget(ctx, "forget-key", &[KEY_KEY])
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Stopped };
        status.credentials = BTreeMap::from([(t!("module.tool.stripe.api_key.label"), KEY_KEY.to_string())]);

        Ok(status)
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }
}

#[derive(Default, Deserialize)]
struct StripeAccount {
    #[serde(default, deserialize_with = "nullable")]
    id: String,
    #[serde(default, deserialize_with = "nullable")]
    settings: Settings,
}

#[derive(Default, Deserialize)]
struct Settings {
    #[serde(default, deserialize_with = "nullable")]
    dashboard: Dashboard,
}

#[derive(Default, Deserialize)]
struct Dashboard {
    #[serde(default, deserialize_with = "nullable")]
    display_name: String,
}

impl Account for Module {
    fn login(&self, ctx: &Context) -> Option<Login> {
        let held = token::held(ctx, KEY_KEY);
        if held.is_empty() {
            return login::signed_out(&t!("login.token.absent", "Stripe"));
        }

        let opened = login::ask(ctx, &[format!("{KEY_KEY}={held}")], &[PROGRAM, "get", "/v1/account"])
            .ok()
            .and_then(|out| json::unmarshal::<Option<StripeAccount>>(out.stdout.as_bytes()).ok())
            .map(Option::unwrap_or_default)
            .filter(|opened| !opened.id.is_empty());

        let Some(opened) = opened else {
            return login::unknown(&t!("login.token.refused", "Stripe"));
        };

        if !opened.settings.dashboard.display_name.is_empty() {
            return login::signed_in(&opened.settings.dashboard.display_name);
        }

        login::signed_in(&opened.id)
    }
}
