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

pub const PROGRAM: &str = "supabase";

pub const BIN_PATH: &str = "/usr/local/bin/supabase";

/// The CLI reads it on its own, so no supabase login is needed once it is in the shell.
const TOKEN_KEY: &str = "SUPABASE_ACCESS_TOKEN";

pub(super) const RELEASE: GitHubRelease = GitHubRelease { repo: "supabase/cli", program: PROGRAM, checksums: "checksums.txt", asset };

fn asset(version: &str) -> String {
    format!("{PROGRAM}_{version}_linux_{}.tar.gz", platform())
}

fn platform() -> &'static str {
    if gocompat::goarch() == "arm64" { "arm64" } else { "amd64" }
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

        let stored = env::get(ctx, TOKEN_KEY)?.is_some();

        Ok(Status { installed: true, configured: stored, version: download::recorded(ctx, ID), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        RELEASE.install_step(ctx, ID, BIN_PATH)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        token::store(ctx, "store-token", TOKEN_KEY, &ctx.secret("access_token"))?;

        token::export(ctx, "export-token", TOKEN_KEY, &ctx.secret("access_token"))
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        RELEASE.upgrade_step(ctx, ID, BIN_PATH)?;

        self.configure(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        RELEASE.remove_step(ctx, ID, BIN_PATH)?;

        token::forget(ctx, "forget-token", &[TOKEN_KEY])
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Stopped };
        status.credentials = BTreeMap::from([(t!("module.tool.supabase.access_token.label"), TOKEN_KEY.to_string())]);

        Ok(status)
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }
}

#[derive(Default, Deserialize)]
struct Organisation {
    #[serde(default, deserialize_with = "nullable")]
    name: String,
}

impl Account for Module {
    /// The CLI never names the account, so the organisations the token opens stand for it.
    fn login(&self, ctx: &Context) -> Option<Login> {
        let held = token::held(ctx, TOKEN_KEY);
        if held.is_empty() {
            return login::signed_out(&t!("login.token.absent", "Supabase"));
        }

        let orgs = login::ask(ctx, &[format!("{TOKEN_KEY}={held}")], &[PROGRAM, "orgs", "list", "-o", "json"])
            .ok()
            .and_then(|out| json::unmarshal::<Option<Vec<Option<Organisation>>>>(out.stdout.as_bytes()).ok());

        let Some(orgs) = orgs else {
            return login::unknown(&t!("login.token.refused", "Supabase"));
        };

        let names: Vec<String> =
            orgs.unwrap_or_default().into_iter().flatten().map(|org| org.name).filter(|name| !name.is_empty()).collect();

        login::signed_in(&names.join(", "))
    }
}
