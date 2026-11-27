use modules::{Context, Outcome, Result, not_installed};
use sys::{file, systemd};

use super::manifest::{ID, manifest};
use super::module::{CONFIG_PATH, PROVIDER, UNIT, ours, write_caddyfile};
use crate::gateway;
use crate::routes::{self, Report, domain_of};

pub fn status(ctx: &Context) -> Result<Report> {
    let installed = ours(ctx);

    Ok(Report {
        provider: installed.then(|| PROVIDER.into()),
        installed,
        state: routes::state(ctx, installed && file::exists(ctx, CONFIG_PATH), UNIT),
        routes: routes::published(ctx, &domain_of(ctx)),
    })
}

pub fn sync(ctx: &Context) -> Result<Report> {
    if !ours(ctx) || domain_of(ctx).is_empty() {
        return Err(not_installed(ID, &manifest().name).into());
    }

    // Enable, not a bare reload: a proxy synced before its module was upgraded would point at a gate not yet there.
    gateway::enable(ctx, &routes::published(ctx, &domain_of(ctx)))?;

    if write_caddyfile(ctx)? {
        ctx.step("reload-service", || {
            systemd::reload(ctx, UNIT)?;

            Ok(Outcome::Done)
        })?;
    }

    status(ctx)
}

pub fn restart(ctx: &Context) -> Result<Report> {
    if !ours(ctx) {
        return Err(not_installed(ID, &manifest().name).into());
    }

    ctx.step("restart-service", || {
        systemd::restart(ctx, UNIT)?;

        Ok(Outcome::Done)
    })?;

    status(ctx)
}
