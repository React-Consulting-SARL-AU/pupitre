use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use contract::{Login, Manifest, ServiceState};
use gocompat::json::{self, nullable};
use i18n::t;
use modules::download::GitHubRelease;
use modules::{Account, Context, Outcome, Result, Status};
use runtime::shell;
use serde::Deserialize;
use sys::path::{base, dir};
use sys::{Command, env, exec, file};

use super::manifest::manifest;
use crate::token;

pub const BINARY_PATH: &str = "/usr/local/bin/neon";
/// The CLI's own help calls it neonctl, so both names must answer.
pub const LINK_PATH: &str = "/usr/local/bin/neonctl";

pub(super) const KEY_KEY: &str = "NEON_API_KEY";
/// Earlier versions also stored NEON_ connection strings; uninstall sweeps every key under this prefix.
pub(super) const KEY_PREFIX: &str = "NEON_";

/// Neon publishes no checksum, so the binary is checked against GitHub's digest of the release asset.
const RELEASE: GitHubRelease = GitHubRelease { repo: "neondatabase/neonctl", program: "neonctl", checksums: "", asset };

fn asset(_: &str) -> String {
    format!("neonctl-linux-{}", node_arch())
}

/// Assets use Node's architecture names, not Go's.
pub(super) fn node_arch() -> &'static str {
    if gocompat::goarch() == "arm64" { "arm64" } else { "x64" }
}

/// --version costs half a second and snapshots ask every few seconds, so it is cached per binary size and date.
pub(super) struct Known {
    pub(super) stamp: String,
    version: String,
}

static KNOWN: Mutex<Known> = Mutex::new(Known { stamp: String::new(), version: String::new() });

pub(super) fn known() -> MutexGuard<'static, Known> {
    KNOWN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn version(ctx: &Context) -> String {
    let stamp = stamp_of(ctx);
    let mut known = known();

    if !stamp.is_empty() && stamp == known.stamp {
        return known.version.clone();
    }

    let Ok(out) = exec(ctx, Command::new(&[BINARY_PATH, "--version"])) else {
        return String::new();
    };

    known.stamp = stamp;
    known.version = out.stdout.trim().to_string();

    known.version.clone()
}

fn stamp_of(ctx: &Context) -> String {
    match ctx.sys().stat_in(&dir(BINARY_PATH), &base(BINARY_PATH)) {
        Ok(node) => format!("{}@{}", node.size_bytes, node.modified_at.unix_timestamp_nanos()),
        Err(_) => String::new(),
    }
}

fn link_target(ctx: &Context) -> String {
    exec(ctx, Command::new(&["readlink", LINK_PATH])).map(|out| out.stdout.trim().to_string()).unwrap_or_default()
}

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !file::exists(ctx, BINARY_PATH) {
            return Ok(Status::default());
        }

        let stored = env::get(ctx, KEY_KEY)?.is_some();

        Ok(Status { installed: true, configured: stored, version: version(ctx), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("install-neonctl", || {
            if file::exists(ctx, BINARY_PATH) {
                return Ok(Outcome::Skipped);
            }

            let version = RELEASE.latest(ctx)?;
            RELEASE.binary(ctx, &version, BINARY_PATH)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("link-neonctl", || {
            if link_target(ctx) == BINARY_PATH {
                return Ok(Outcome::Skipped);
            }

            exec(ctx, Command::new(&["ln", "-sfn", BINARY_PATH, LINK_PATH]))?;

            Ok(Outcome::Done)
        })
    }

    /// neonctl has no token login and reads NEON_API_KEY, so the dev shell must carry it too.
    fn configure(&self, ctx: &Context) -> Result<()> {
        token::store(ctx, "store-key", KEY_KEY, &ctx.secret("api_key"))?;

        token::export(ctx, "export-key", KEY_KEY, &ctx.secret("api_key"))
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-neonctl", || {
            if !file::exists(ctx, BINARY_PATH) {
                return Ok(Outcome::Skipped);
            }

            let latest = RELEASE.latest(ctx)?;
            if latest == version(ctx) {
                return Ok(Outcome::Skipped);
            }

            RELEASE.binary(ctx, &latest, BINARY_PATH)?;

            Ok(Outcome::Done)
        })?;

        self.configure(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        ctx.step("remove-neonctl", || Ok(if file::remove(ctx, BINARY_PATH)? { Outcome::Done } else { Outcome::Skipped }))?;

        ctx.step("unlink-neonctl", || {
            if link_target(ctx).is_empty() {
                return Ok(Outcome::Skipped);
            }

            exec(ctx, Command::new(&["rm", "-f", LINK_PATH]))?;

            Ok(Outcome::Done)
        })?;

        ctx.step("forget-key", || {
            let keys = env::keys(ctx)?;
            let mut forgotten = shell::unset_user_env(ctx, KEY_KEY)?;

            for key in keys.iter().filter(|key| key.starts_with(KEY_PREFIX)) {
                let removed = env::unset(ctx, key)?;

                forgotten = forgotten || removed;
            }

            Ok(if forgotten { Outcome::Done } else { Outcome::Skipped })
        })
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Stopped };
        status.credentials = BTreeMap::from([(t!("module.tool.neon.api_key.label"), KEY_KEY.to_string())]);

        Ok(status)
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }
}

#[derive(Default, Deserialize)]
struct Me {
    #[serde(default, deserialize_with = "nullable")]
    login: String,
    #[serde(default, deserialize_with = "nullable")]
    email: String,
}

impl Account for Module {
    /// Without a key neonctl opens a browser sign-in nobody watches and waits, so it is only asked with one.
    fn login(&self, ctx: &Context) -> Option<Login> {
        let key = token::held(ctx, KEY_KEY);
        if key.is_empty() {
            return login::signed_out(&t!("login.token.absent", "Neon"));
        }

        let me = login::ask(ctx, &[format!("{KEY_KEY}={key}")], &[BINARY_PATH, "me", "-o", "json"])
            .ok()
            .and_then(|out| json::unmarshal::<Option<Me>>(out.stdout.as_bytes()).ok());

        let Some(me) = me else {
            return login::unknown(&t!("login.token.refused", "Neon"));
        };

        let me = me.unwrap_or_default();

        if !me.email.is_empty() {
            return login::signed_in(&me.email);
        }

        login::signed_in(&me.login)
    }
}
