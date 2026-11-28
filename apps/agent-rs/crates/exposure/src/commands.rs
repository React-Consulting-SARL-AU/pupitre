use std::sync::Arc;

use contract::ErrorCode;
use i18n::t;
use modules::{Context, Engine, Result, emitter, refusal};
use protocol::Server;

use crate::routes::{Report, STATE_ABSENT};
use crate::{caddy, cloudflare, gateway};

type Reporter = Arc<dyn Fn(&Context) -> Result<Report> + Send + Sync>;

#[derive(Clone)]
struct Provider {
    id: &'static str,
    status: Reporter,
    sync: Reporter,
    restart: Reporter,
}

fn providers() -> Vec<Provider> {
    vec![
        Provider {
            id: cloudflare::ID,
            status: Arc::new(cloudflare::status),
            sync: Arc::new(cloudflare::sync),
            restart: Arc::new(cloudflare::restart),
        },
        Provider { id: caddy::ID, status: Arc::new(caddy::status), sync: Arc::new(caddy::sync), restart: Arc::new(caddy::restart) },
    ]
}

pub fn register_commands(server: &mut Server, engine: Arc<Engine>) {
    let shared = engine.clone();
    server.register("tunnel.status", move |_, _| status(&shared, &providers()).map_err(refusal));

    let shared = engine.clone();
    server.register("tunnel.sync", move |ctx, _| acting(&shared, &providers(), ctx, |provider| &provider.sync).map_err(refusal));

    server.register("tunnel.restart", move |ctx, _| acting(&engine, &providers(), ctx, |provider| &provider.restart).map_err(refusal));
}

fn status(engine: &Engine, providers: &[Provider]) -> Result<Report> {
    let Some(chosen) = installed(engine, providers)? else {
        return Ok(Report { state: STATE_ABSENT.into(), ..Report::default() });
    };

    inspect(engine, &chosen, &chosen.status)
}

fn acting(engine: &Engine, providers: &[Provider], ctx: &protocol::Context, pick: impl Fn(&Provider) -> &Reporter) -> Result<Report> {
    let Some(chosen) = installed(engine, providers)? else {
        return Err(protocol::Error::new(ErrorCode::ServiceNotFound, t!("exposure.none")).with_fix(t!("exposure.none.fix")).into());
    };

    engine.command(chosen.id, emitter(ctx), |mctx| pick(&chosen)(mctx))
}

/// Read-only, so it skips the run lock and the license: an install under way must not read as absent.
fn inspect(engine: &Engine, chosen: &Provider, run: &Reporter) -> Result<Report> {
    engine.inspect(chosen.id, |mctx| run(mctx))
}

/// tunnel.sync for a caller that already holds the run lock.
pub fn resync(sibling: &dyn Fn(&str) -> Option<Context>) -> Result<bool> {
    resync_among(&providers(), sibling)
}

fn resync_among(providers: &[Provider], sibling: &dyn Fn(&str) -> Option<Context>) -> Result<bool> {
    for candidate in providers {
        let Some(ctx) = sibling(candidate.id) else {
            continue;
        };

        if (candidate.status)(&ctx)?.installed {
            (candidate.sync)(&ctx)?;

            return Ok(true);
        }
    }

    Ok(false)
}

/// Run by `serve` as it opens, never the daemon whose unit keeps /etc read-only: an update gates every name unasked.
pub fn settle(engine: &Engine) -> Result<()> {
    let Some(chosen) = installed(engine, &providers())? else {
        return Ok(());
    };

    if engine.inspect(chosen.id, |ctx| Ok(gateway::current(ctx)))? {
        return Ok(());
    }

    engine.command(chosen.id, None, |ctx| (chosen.sync)(ctx).map(|_| ()))
}

/// An unreadable module is an error, never an absence: answering absent once had a live tunnel deleted by name.
fn installed(engine: &Engine, providers: &[Provider]) -> Result<Option<Provider>> {
    for candidate in providers {
        if engine.inspect(candidate.id, |mctx| Ok((candidate.status)(mctx)?.installed))? {
            return Ok(Some(candidate.clone()));
        }
    }

    Ok(None)
}

#[cfg(test)]
mod tests;
