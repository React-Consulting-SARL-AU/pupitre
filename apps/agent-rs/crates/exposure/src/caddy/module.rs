use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use contract::{FieldProblem, Manifest};
use i18n::t;
use modules::{Context, Outcome, Preflighter, Result, Status, StepError, port_taken, problems};
use sys::{Command, apt, env, file, systemd, ufw};

use super::caddyfile::caddyfile;
use super::manifest::{DEFAULT_HTTP_PORT, DEFAULT_HTTPS_PORT, manifest};
use crate::gateway;
use crate::routes::{self, MODE_PATH, domain_of};

pub const UNIT: &str = "caddy";

/// Tags this module's firewall rules apart from the client's own.
const COMMENT: &str = "caddy";

pub const PROVIDER: &str = "caddy";

pub(super) const PKG: &str = "caddy";

const KEY_URL: &str = "https://dl.cloudsmith.io/public/caddy/stable/gpg.key";
const KEYRING_DIR: &str = "/etc/apt/keyrings";
const KEYRING_PATH: &str = "/etc/apt/keyrings/caddy-stable.asc";
const SOURCE_PATH: &str = "/etc/apt/sources.list.d/caddy-stable.list";
const SOURCE_LINE: &str =
    "deb [signed-by=/etc/apt/keyrings/caddy-stable.asc] https://dl.cloudsmith.io/public/caddy/stable/deb/debian any-version main\n";

const CONFIG_DIR: &str = "/etc/caddy";
pub(super) const CONFIG_PATH: &str = "/etc/caddy/Caddyfile";
pub(super) const CANDIDATE_PATH: &str = "/etc/caddy/.Caddyfile.pupitre";

pub(super) const PORTS_KEY: &str = "CADDY_PORTS";

pub struct Module;

/// A caddy the client installed for something else is not ours: the exposure marker decides.
pub(super) fn ours(ctx: &Context) -> bool {
    apt::installed(ctx, PKG) && file::same(ctx, MODE_PATH, &routes::marker(PROVIDER))
}

impl Preflighter for Module {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem> {
        problems([port_taken(ctx, "http_port"), port_taken(ctx, "https_port")])
    }
}

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !ours(ctx) {
            return Ok(Status::default());
        }

        Ok(Status { installed: true, version: apt::version(ctx, PKG)?, configured: file::exists(ctx, CONFIG_PATH), ..Status::default() })
    }

    /// Ubuntu's own caddy trails upstream by a long way, hence Caddy's repository.
    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("add-repository", || {
            if file::exists(ctx, KEYRING_PATH) && file::same(ctx, SOURCE_PATH, SOURCE_LINE.as_bytes()) {
                return Ok(Outcome::Skipped);
            }

            ctx.sys().mkdir_all(KEYRING_DIR, 0o755)?;
            apt::download_key(ctx, KEY_URL, KEYRING_PATH)?;
            sys::exec(ctx, Command::new(&["chmod", "0644", KEYRING_PATH]))?;
            file::write_atomic(ctx, SOURCE_PATH, SOURCE_LINE.as_bytes(), 0o644)?;
            apt::refresh_added(ctx, SOURCE_PATH, &[KEYRING_PATH])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("install-caddy", || {
            if apt::installed(ctx, PKG) {
                return Ok(Outcome::Skipped);
            }

            apt::install(ctx, &[PKG])?;

            Ok(Outcome::Done)
        })
    }

    /// Mode and domain come before the Caddyfile: the registry resolves the routes against the stored domain.
    fn configure(&self, ctx: &Context) -> Result<()> {
        routes::move_routes(ctx)?;
        declare_mode(ctx)?;
        gateway::enable(ctx, &routes::published(ctx, &domain_of(ctx)))?;

        let changed = write_caddyfile(ctx)?;
        sync_firewall(ctx)?;

        reload(ctx, changed)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-caddy", || if apt::upgrade(ctx, PKG)? { Ok(Outcome::Done) } else { Ok(Outcome::Skipped) })?;

        self.configure(ctx)
    }

    /// Certificates under /var/lib/caddy belong to the client's domain and are left in place.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        let held_by_another = routes::held_by_another(ctx, PROVIDER);

        ctx.step("stop-service", || {
            if !systemd::active(ctx, UNIT) {
                return Ok(Outcome::Skipped);
            }

            systemd::disable(ctx, UNIT)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("close-firewall", || {
            let mut closed = false;

            for rule in owned(ctx) {
                closed = ufw::run(ctx, &["delete", "allow", rule.as_str()]).is_ok() || closed;
            }

            if !closed {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-caddy", || {
            if !apt::installed(ctx, PKG) {
                return Ok(Outcome::Skipped);
            }

            apt::remove(ctx, &[PKG])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-config", || {
            let mut paths = vec![SOURCE_PATH];
            if file::same(ctx, MODE_PATH, &routes::marker(PROVIDER)) {
                paths.push(MODE_PATH);
            }

            let mut cleared = false;
            for path in paths {
                cleared = file::remove(ctx, path)? || cleared;
            }

            if !cleared {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        if !held_by_another {
            gateway::disable(ctx)?;
        }

        ctx.step("forget-domain", || {
            let mut keys = vec![PORTS_KEY];
            if !held_by_another {
                keys.push(env::DOMAIN_KEY);
            }

            let mut forgotten = false;
            for key in keys {
                forgotten = env::unset(ctx, key)? || forgotten;
            }

            if !forgotten {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = systemd::state(ctx, UNIT);
        status.unit = UNIT.into();
        status.port = https_port(ctx);
        status.credentials = BTreeMap::from([(t!("module.exposure.caddy.credential.domain.label"), env::DOMAIN_KEY.to_string())]);

        Ok(status)
    }
}

/// An identical Caddyfile is still validated: an upgraded Caddy may refuse what the previous version took.
pub(super) fn write_caddyfile(ctx: &Context) -> Result<bool> {
    let content = render(ctx);
    let changed = Cell::new(false);
    let refused = Cell::new(false);

    let written = ctx.step("write-caddyfile", || {
        if file::same(ctx, CONFIG_PATH, &content) {
            if let Err(error) = validate(ctx, CONFIG_PATH) {
                refused.set(true);
                return Err(error);
            }

            return Ok(Outcome::Skipped);
        }

        ctx.sys().mkdir_all(CONFIG_DIR, 0o755)?;
        file::write_atomic(ctx, CANDIDATE_PATH, &content, 0o644)?;

        let replaced = (|| {
            if let Err(error) = validate(ctx, CANDIDATE_PATH) {
                refused.set(true);
                return Err(error);
            }

            changed.set(true);
            file::write_atomic(ctx, CONFIG_PATH, &content, 0o644)?;

            Ok(Outcome::Done)
        })();

        let _ = file::remove(ctx, CANDIDATE_PATH);

        replaced
    });

    match written {
        Err(error) if refused.get() => match error.downcast_ref::<StepError>() {
            Some(step) => Err(protocol::Error::bad_request(step.message.clone()).with_fix(t!("modules.caddy.invalid.fix")).into()),
            None => Err(error),
        },
        Err(error) => Err(error),
        Ok(()) => Ok(changed.get()),
    }
}

/// Rules are <port>/tcp with the module's comment, kept apart from core.hardening's bare 22 and 443.
fn sync_firewall(ctx: &Context) -> Result<()> {
    ctx.step("sync-firewall", || {
        let wanted = wanted_rules(ctx);
        let opened = owned(ctx);

        let stale: Vec<&String> = opened.iter().filter(|rule| !wanted.contains(rule)).collect();
        let missing: Vec<&String> = wanted.iter().filter(|rule| !opened.contains(*rule)).collect();

        if stale.is_empty() && missing.is_empty() {
            return Ok(Outcome::Skipped);
        }

        for rule in stale {
            if ufw::run(ctx, &["delete", "allow", rule.as_str()]).is_err() {
                ctx.warn(&t!("warn.caddy.ufw.refused", rule.as_str()));
                return Ok(Outcome::Done);
            }
        }

        for rule in missing {
            if ufw::run(ctx, &["allow", rule.as_str(), "comment", COMMENT]).is_err() {
                ctx.warn(&t!("warn.caddy.ufw.refused", rule.as_str()));
                return Ok(Outcome::Done);
            }
        }

        Ok(Outcome::Done)
    })
}

fn declare_mode(ctx: &Context) -> Result<()> {
    routes::declare_mode(ctx, PROVIDER)?;

    ctx.step("store-domain", || {
        let ports = format!("{},{}", http_port(ctx), https_port(ctx));

        let mut stored = false;
        for (key, value) in [(env::DOMAIN_KEY, ctx.string("domain")), (PORTS_KEY, ports)] {
            stored = env::set(ctx, key, &value)? || stored;
        }

        if !stored {
            return Ok(Outcome::Skipped);
        }

        Ok(Outcome::Done)
    })
}

/// A reload keeps certificates and open connections; only a changed Caddyfile is worth one.
fn reload(ctx: &Context, changed: bool) -> Result<()> {
    ctx.step("enable-service", || {
        if systemd::active(ctx, UNIT) && !changed {
            return Ok(Outcome::Skipped);
        }

        systemd::enable(ctx, UNIT)?;

        if systemd::active(ctx, UNIT) {
            systemd::reload(ctx, UNIT)?;
        } else {
            systemd::restart(ctx, UNIT)?;
        }

        Ok(Outcome::Done)
    })
}

/// systemctl reload leaves the reason in Caddy's journal; caddy validate brings it into the step.
fn validate(ctx: &Context, path: &str) -> Result<()> {
    let Err(error) = sys::exec(ctx, Command::new(&["caddy", "validate", "--config", path, "--adapter", "caddyfile"])) else {
        return Ok(());
    };

    let out = error.output().cloned().unwrap_or_default();
    let said = format!("{}\n{}", out.stderr, out.stdout).trim().replace(CANDIDATE_PATH, CONFIG_PATH);

    Err(t!("modules.caddy.invalid", CONFIG_PATH, said).into())
}

fn render(ctx: &Context) -> Vec<u8> {
    caddyfile(&ctx.string("email"), http_port(ctx), https_port(ctx), &routes::published(ctx, &domain_of(ctx)))
}

fn wanted_rules(ctx: &Context) -> Vec<String> {
    vec![format!("{}/tcp", http_port(ctx)), format!("{}/tcp", https_port(ctx))]
}

fn http_port(ctx: &Context) -> i64 {
    port_or(ctx, "http_port", DEFAULT_HTTP_PORT)
}

fn https_port(ctx: &Context) -> i64 {
    port_or(ctx, "https_port", DEFAULT_HTTPS_PORT)
}

fn port_or(ctx: &Context, key: &str, fallback: i64) -> i64 {
    let chosen = ctx.int(key);
    if chosen > 0 { chosen } else { fallback }
}

/// Read by comment whether ufw is up or not, sorted: the hardening may come after this module.
pub(super) fn owned(ctx: &Context) -> BTreeSet<String> {
    ufw::commented(ctx, COMMENT).into_iter().collect()
}
