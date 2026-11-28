use std::collections::BTreeMap;

use base64::Engine as _;
use base64::alphabet::URL_SAFE;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use contract::{Login, Manifest, ServiceState};
use gocompat::json::{self, nullable};
use i18n::t;
use modules::download::{self, GitHubRelease};
use modules::{Account, Context, Outcome, Result, Status, quiet};
use runtime::shell;
use serde::Deserialize;
use sys::{Command, env, file, user};

use super::manifest::{ID, manifest};
use crate::token;

pub const PROGRAM: &str = "infisical";

pub const BIN_PATH: &str = "/usr/local/bin/infisical";

/// The CLI's own names: `infisical login --method=universal-auth` reads them with no flag.
pub(super) const CLIENT_ID_KEY: &str = "INFISICAL_UNIVERSAL_AUTH_CLIENT_ID";
pub(super) const CLIENT_SECRET_KEY: &str = "INFISICAL_UNIVERSAL_AUTH_CLIENT_SECRET";
pub(super) const DOMAIN_KEY: &str = "INFISICAL_DOMAIN";

pub(super) const RELEASE: GitHubRelease = GitHubRelease { repo: "Infisical/cli", program: PROGRAM, checksums: "checksums.txt", asset };

fn asset(version: &str) -> String {
    format!("cli_{version}_linux_{}.tar.gz", gocompat::goarch())
}

/// Go's RawURLEncoding: no padding, and trailing bits are not checked.
const RAW_URL: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::RequireNone).with_decode_allow_trailing_bits(true),
);

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !file::exists(ctx, BIN_PATH) {
            return Ok(Status::default());
        }

        let stored = env::get(ctx, CLIENT_SECRET_KEY)?.is_some();

        Ok(Status { installed: true, configured: stored, version: download::recorded(ctx, ID), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        RELEASE.install_step(ctx, ID, BIN_PATH)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let held = given(ctx);

        let rotated = store_identity(ctx, &held)?;
        export_identity(ctx, &held)?;

        verify_identity(ctx, &held, rotated)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        RELEASE.upgrade_step(ctx, ID, BIN_PATH)?;

        self.configure(ctx)
    }

    /// The .env.local files produced belong to the projects and stay.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        RELEASE.remove_step(ctx, ID, BIN_PATH)?;

        token::forget(ctx, "forget-identity", &[CLIENT_ID_KEY, CLIENT_SECRET_KEY, DOMAIN_KEY])
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Stopped };

        if status.configured {
            status.credentials = BTreeMap::from([
                (t!("module.tool.infisical.client_id.label"), CLIENT_ID_KEY.to_string()),
                (t!("module.tool.infisical.client_secret.label"), CLIENT_SECRET_KEY.to_string()),
            ]);
        }

        Ok(status)
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }
}

fn store_identity(ctx: &Context, held: &Identity) -> Result<bool> {
    let mut rotated = false;

    ctx.step("store-identity", || {
        for (key, value) in held.variables() {
            let stored = env::set(ctx, key, value)?;

            rotated = rotated || stored;
        }

        Ok(if rotated { Outcome::Done } else { Outcome::Skipped })
    })?;

    Ok(rotated)
}

/// The CLI takes no access token from these: they let `infisical login --method=universal-auth` in a terminal ask for one with no flag.
fn export_identity(ctx: &Context, held: &Identity) -> Result<()> {
    ctx.step("export-identity", || {
        let mut exported = false;

        for (key, value) in held.variables() {
            let changed = shell::set_user_env(ctx, key, value)?;

            exported = exported || changed;
        }

        Ok(if exported { Outcome::Done } else { Outcome::Skipped })
    })
}

/// An identity Infisical refuses would fail project.env much later, far from its cause; only a new one is worth the round trip.
fn verify_identity(ctx: &Context, held: &Identity, rotated: bool) -> Result<()> {
    ctx.step("verify-identity", || {
        if !rotated {
            return Ok(Outcome::Skipped);
        }

        if access_token(ctx, held).is_err() {
            ctx.warn(&t!("warn.infisical.identity.refused", held.domain.as_str()));
        }

        Ok(Outcome::Done)
    })
}

impl Account for Module {
    fn login(&self, ctx: &Context) -> Option<Login> {
        let held = stored(ctx);
        if !held.complete() {
            return login::signed_out(&t!("login.token.absent", "Infisical"));
        }

        let Ok(out) = login::ask(ctx, &held.environment(), &login_argv()) else {
            return login::unknown(&t!("login.token.refused", "Infisical"));
        };

        login::signed_in(&account_of(out.stdout.trim(), &held.client_id))
    }
}

pub(super) struct Identity {
    domain: String,
    client_id: String,
    client_secret: String,
}

impl Identity {
    fn variables(&self) -> [(&'static str, &str); 3] {
        [(DOMAIN_KEY, &self.domain), (CLIENT_ID_KEY, &self.client_id), (CLIENT_SECRET_KEY, &self.client_secret)]
    }

    pub(super) fn complete(&self) -> bool {
        !self.client_id.is_empty() && !self.client_secret.is_empty()
    }

    /// Telemetry is off: what the server asks of Infisical is nobody else's business.
    pub(super) fn environment(&self) -> Vec<String> {
        let mut environment = vec!["INFISICAL_DISABLE_TELEMETRY=1".to_string()];

        environment
            .extend(self.variables().into_iter().filter(|(_, value)| !value.is_empty()).map(|(key, value)| format!("{key}={value}")));

        environment
    }
}

fn given(ctx: &Context) -> Identity {
    Identity { domain: ctx.string("domain"), client_id: ctx.string("client_id"), client_secret: ctx.secret("client_secret") }
}

/// What the last Configure left, for the commands that run outside an install.
pub(super) fn stored(ctx: &Context) -> Identity {
    Identity {
        domain: token::held(ctx, DOMAIN_KEY),
        client_id: token::held(ctx, CLIENT_ID_KEY),
        client_secret: token::held(ctx, CLIENT_SECRET_KEY),
    }
}

fn login_argv() -> [&'static str; 5] {
    [PROGRAM, "login", "--method=universal-auth", "--silent", "--plain"]
}

/// A machine identity's access token expires: one is asked for each use, never kept.
pub(super) fn access_token(ctx: &Context, held: &Identity) -> Result<String> {
    let mut environment = user::environment(shell::USER);
    environment.extend(held.environment());

    let result = quiet(
        ctx,
        Command {
            user: shell::USER.into(),
            dir: shell::HOME.into(),
            env: environment,
            timeout: Some(login::TIMEOUT),
            ..Command::new(&login_argv())
        },
    );

    let printed = match &result {
        Ok(out) => out.stdout.clone(),
        Err(error) => error.output().map(|out| out.stdout.clone()).unwrap_or_default(),
    };

    let access_token = printed.trim().to_string();
    ctx.hide(&[&access_token]);

    result?;

    if access_token.is_empty() {
        return Err(t!("infisical.login.empty").into());
    }

    Ok(access_token)
}

#[derive(Default, Deserialize)]
struct Claims {
    #[serde(rename = "identityName", default, deserialize_with = "nullable")]
    identity_name: String,
}

/// The access token is a JWT that names its identity; the client ID stands for an identity it does not name.
fn account_of(access_token: &str, client_id: &str) -> String {
    let parts: Vec<&str> = access_token.split('.').collect();
    if parts.len() != 3 {
        return client_id.to_string();
    }

    let Ok(payload) = RAW_URL.decode(parts[1]) else {
        return client_id.to_string();
    };

    match json::unmarshal::<Option<Claims>>(&payload) {
        Ok(Some(claims)) if !claims.identity_name.is_empty() => claims.identity_name,
        _ => client_id.to_string(),
    }
}
