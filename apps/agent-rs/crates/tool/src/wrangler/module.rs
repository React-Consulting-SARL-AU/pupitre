use std::collections::BTreeMap;

use contract::{Login, Manifest, ServiceState};
use gocompat::json::{self, nullable};
use i18n::t;
use modules::{Account, Context, Result, Status};
use runtime::mise;
use serde::Deserialize;
use sys::env;

use super::manifest::manifest;
use crate::token;

pub const PROGRAM: &str = "wrangler";

pub(super) const TOOL: &str = "npm:wrangler";

/// wrangler reads both on its own and has no token login, so the dev shell must carry them too.
pub(super) const TOKEN_KEY: &str = "CLOUDFLARE_API_TOKEN";
pub(super) const ACCOUNT_KEY: &str = "CLOUDFLARE_ACCOUNT_ID";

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
        token::store(ctx, "store-token", TOKEN_KEY, &ctx.secret("api_token"))?;
        token::store(ctx, "store-account", ACCOUNT_KEY, &ctx.string("account_id"))?;
        token::export(ctx, "export-token", TOKEN_KEY, &ctx.secret("api_token"))?;

        token::export(ctx, "export-account", ACCOUNT_KEY, &ctx.string("account_id"))
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        CLI.upgrade(ctx)?;

        self.configure(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        CLI.remove(ctx)?;

        token::forget(ctx, "forget-token", &[TOKEN_KEY, ACCOUNT_KEY])
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Stopped };
        status.credentials = BTreeMap::from([(t!("module.tool.wrangler.api_token.label"), TOKEN_KEY.to_string())]);

        Ok(status)
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }
}

#[derive(Default, Deserialize)]
struct Whoami {
    #[serde(rename = "loggedIn", default, deserialize_with = "nullable")]
    logged_in: bool,
    #[serde(default, deserialize_with = "nullable")]
    email: String,
    #[serde(default, deserialize_with = "nullable")]
    accounts: Vec<Option<CloudflareAccount>>,
}

#[derive(Default, Deserialize)]
struct CloudflareAccount {
    #[serde(default, deserialize_with = "nullable")]
    id: String,
    #[serde(default, deserialize_with = "nullable")]
    name: String,
}

impl Account for Module {
    /// An account-scoped token carries no email, so the account it opens stands for it.
    fn login(&self, ctx: &Context) -> Option<Login> {
        let held = token::held(ctx, TOKEN_KEY);
        if held.is_empty() {
            return login::signed_out(&t!("login.token.absent", "Cloudflare"));
        }

        let account = token::held(ctx, ACCOUNT_KEY);
        let variables = [format!("{TOKEN_KEY}={held}"), format!("{ACCOUNT_KEY}={account}")];

        let who = login::ask(ctx, &variables, &[PROGRAM, "whoami", "--json"])
            .ok()
            .and_then(|out| json::unmarshal::<Option<Whoami>>(out.stdout.as_bytes()).ok())
            .map(Option::unwrap_or_default)
            .filter(|who| who.logged_in);

        let Some(who) = who else {
            return login::unknown(&t!("login.token.refused", "Cloudflare"));
        };

        login::signed_in(&who.name(&account))
    }
}

impl Whoami {
    fn name(self, account: &str) -> String {
        if !self.email.is_empty() {
            return self.email;
        }

        let accounts: Vec<CloudflareAccount> = self.accounts.into_iter().map(Option::unwrap_or_default).collect();

        if let Some(held) = accounts.iter().find(|held| held.id == account) {
            return held.name.clone();
        }

        accounts.into_iter().next().map(|first| first.name).unwrap_or_default()
    }
}
