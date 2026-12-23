use std::cell::Cell;
use std::collections::BTreeMap;

use contract::Manifest;
use i18n::t;
use modules::{Context, Outcome, Result, Status};
use sys::{apt, env, file, systemd};

use super::manifest::manifest;
use crate::routes::{self, MODE_PATH};
use crate::{cloudflared, gateway};

pub const UNIT: &str = cloudflared::UNIT;

pub const PROVIDER: &str = "cloudflare";

pub struct Module;

pub(super) fn ours(ctx: &Context) -> bool {
    cloudflared::installed(ctx) && file::same(ctx, MODE_PATH, &routes::marker(PROVIDER))
}

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !ours(ctx) {
            return Ok(Status::default());
        }

        Ok(Status {
            installed: true,
            version: cloudflared::version(ctx)?,
            configured: file::exists(ctx, cloudflared::CONFIG_PATH) && file::exists(ctx, cloudflared::CREDENTIALS_PATH),
            ..Status::default()
        })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("install-cloudflared", || {
            if cloudflared::installed(ctx) {
                return Ok(Outcome::Skipped);
            }

            cloudflared::install(ctx)?;

            Ok(Outcome::Done)
        })
    }

    /// The domain is stored before the ingress: the registry resolves the routes against it.
    fn configure(&self, ctx: &Context) -> Result<()> {
        let credentials = write_credentials(ctx)?;

        routes::move_routes(ctx)?;
        store_domain(ctx)?;
        gateway::enable(ctx, &routes::published(ctx, &ctx.string("domain")))?;

        let ingress = write_ingress(ctx)?;
        routes::declare_mode(ctx, PROVIDER)?;

        service(ctx, credentials || ingress)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-cloudflared", || if apt::upgrade(ctx, cloudflared::PKG)? { Ok(Outcome::Done) } else { Ok(Outcome::Skipped) })?;

        self.configure(ctx)
    }

    /// The tunnel and its DNS records live on the client's Cloudflare account and are left untouched.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        let held_by_another = routes::held_by_another(ctx, PROVIDER);

        ctx.step("stop-service", || {
            if !file::exists(ctx, cloudflared::UNIT_PATH) {
                return Ok(Outcome::Skipped);
            }

            systemd::disable(ctx, UNIT)?;

            if !file::remove(ctx, cloudflared::UNIT_PATH)? {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-config", || {
            let mut paths =
                vec![cloudflared::CONFIG_PATH, cloudflared::CREDENTIALS_PATH, cloudflared::SOURCE_PATH, cloudflared::KEYRING_PATH];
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

        ctx.step("remove-cloudflared", || {
            if !cloudflared::installed(ctx) {
                return Ok(Outcome::Skipped);
            }

            apt::remove(ctx, &[cloudflared::PKG])?;

            Ok(Outcome::Done)
        })?;

        if !held_by_another {
            gateway::disable(ctx)?;
        }

        ctx.step("forget-domain", || {
            if held_by_another || !routes::forget_names(ctx)? {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = systemd::state(ctx, UNIT);
        status.unit = UNIT.into();
        status.credentials = BTreeMap::from([(t!("module.exposure.cloudflare.credential.domain.label"), env::DOMAIN_KEY.to_string())]);

        Ok(status)
    }
}

fn write_credentials(ctx: &Context) -> Result<bool> {
    let changed = Cell::new(false);

    ctx.step("write-credentials", || {
        let wanted = cloudflared::Credentials {
            account_tag: ctx.string("account_tag"),
            tunnel_id: ctx.string("tunnel_id"),
            tunnel_secret: ctx.secret("tunnel_secret"),
        };

        if file::same(ctx, cloudflared::CREDENTIALS_PATH, &wanted.encode()) {
            return Ok(Outcome::Skipped);
        }

        changed.set(true);
        cloudflared::write_credentials(ctx, &wanted)?;

        Ok(Outcome::Done)
    })?;

    Ok(changed.get())
}

fn write_ingress(ctx: &Context) -> Result<bool> {
    let changed = Cell::new(false);

    ctx.step("write-ingress", || {
        let content = cloudflared::ingress(&ctx.string("tunnel_id"), &routes::published(ctx, &ctx.string("domain")));
        if file::same(ctx, cloudflared::CONFIG_PATH, &content) {
            return Ok(Outcome::Skipped);
        }

        ctx.sys().mkdir_all(cloudflared::CONFIG_DIR, 0o755)?;
        changed.set(true);
        file::write_atomic(ctx, cloudflared::CONFIG_PATH, &content, 0o644)?;

        Ok(Outcome::Done)
    })?;

    Ok(changed.get())
}

fn store_domain(ctx: &Context) -> Result<()> {
    ctx.step("store-domain", || {
        let domain = env::set(ctx, env::DOMAIN_KEY, &ctx.string("domain"))?;
        let naming = routes::store_naming(ctx)?;

        if domain || naming { Ok(Outcome::Done) } else { Ok(Outcome::Skipped) }
    })
}

/// A running daemon keeps the credentials and ingress it read at start, so rewriting either needs a restart.
fn service(ctx: &Context, config_changed: bool) -> Result<()> {
    let written = Cell::new(false);

    ctx.step("write-service", || {
        if file::same(ctx, cloudflared::UNIT_PATH, cloudflared::UNIT_FILE.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        written.set(true);
        systemd::write_unit(ctx, UNIT, cloudflared::UNIT_FILE.as_bytes())?;

        Ok(Outcome::Done)
    })?;

    ctx.step("enable-service", || {
        let running = systemd::active(ctx, UNIT);

        if running && !written.get() && !config_changed {
            return Ok(Outcome::Skipped);
        }

        systemd::enable(ctx, UNIT).map_err(|error| cloudflared::start_failure(ctx, error.into()))?;

        // enable --now already started a unit that was down; restarting it would wait out a failed start twice.
        if running {
            systemd::restart(ctx, UNIT).map_err(|error| cloudflared::start_failure(ctx, error.into()))?;
        }

        Ok(Outcome::Done)
    })?;

    ctx.step("verify-tunnel", || {
        cloudflared::registered(ctx)?;

        let (serving, said) = cloudflared::serving(ctx);
        if !serving {
            ctx.warn(&t!("warn.cloudflare.tunnel.unready", said));
        }

        Ok(Outcome::Done)
    })
}
