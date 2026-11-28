use modules::{Context, Outcome, Result, not_installed};
use sys::{file, systemd};

use super::manifest::{ID, manifest};
use super::module::{PROVIDER, UNIT, ours};
use crate::routes::{self, Report, domain_of};
use crate::{cloudflared, gateway};

pub fn status(ctx: &Context) -> Result<Report> {
    let installed = ours(ctx);

    Ok(Report {
        provider: installed.then(|| PROVIDER.into()),
        installed,
        state: routes::state(ctx, installed && file::exists(ctx, cloudflared::UNIT_PATH), UNIT),
        routes: routes::published(ctx, &domain_of(ctx)),
    })
}

/// DNS is the app's job: it reads these routes to write the records.
pub fn sync(ctx: &Context) -> Result<Report> {
    if !ours(ctx) {
        return Err(not_installed(ID, &manifest().name).into());
    }

    let id = cloudflared::recorded(ctx).tunnel_id;
    if id.is_empty() {
        return Err(not_installed(ID, &manifest().name).into());
    }

    let published = routes::published(ctx, &domain_of(ctx));

    // Enable, not a bare reload: a tunnel synced before its module was upgraded would point at a gate not yet there.
    gateway::enable(ctx, &published)?;

    let content = cloudflared::ingress(&id, &published);

    ctx.step("write-ingress", || {
        if file::same(ctx, cloudflared::CONFIG_PATH, &content) {
            return Ok(Outcome::Skipped);
        }

        file::write_atomic(ctx, cloudflared::CONFIG_PATH, &content, 0o644)?;
        systemd::restart(ctx, UNIT)?;

        Ok(Outcome::Done)
    })?;

    status(ctx)
}

pub fn restart(ctx: &Context) -> Result<Report> {
    if !file::exists(ctx, cloudflared::UNIT_PATH) {
        return Err(not_installed(ID, &manifest().name).into());
    }

    ctx.step("restart-service", || {
        systemd::restart(ctx, UNIT)?;

        Ok(Outcome::Done)
    })?;

    status(ctx)
}
