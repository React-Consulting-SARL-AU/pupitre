use modules::{Context, Outcome, Result};
use runtime::shell;
use sys::env;

pub(crate) fn store(ctx: &Context, step: &str, key: &str, value: &str) -> Result<()> {
    ctx.step(step, || {
        let changed = env::set(ctx, key, value)?;

        Ok(if changed { Outcome::Done } else { Outcome::Skipped })
    })
}

pub(crate) fn export(ctx: &Context, step: &str, key: &str, value: &str) -> Result<()> {
    ctx.step(step, || {
        let changed = shell::set_user_env(ctx, key, value)?;

        Ok(if changed { Outcome::Done } else { Outcome::Skipped })
    })
}

pub(crate) fn forget(ctx: &Context, step: &str, keys: &[&str]) -> Result<()> {
    ctx.step(step, || {
        let mut forgotten = false;

        for key in keys {
            let removed = env::unset(ctx, key)?;
            let exported = shell::unset_user_env(ctx, key)?;

            forgotten = forgotten || removed || exported;
        }

        Ok(if forgotten { Outcome::Done } else { Outcome::Skipped })
    })
}

/// What /etc/pupitre/env holds under key, empty when absent or unreadable.
pub(crate) fn held(ctx: &Context, key: &str) -> String {
    env::get(ctx, key).ok().flatten().unwrap_or_default()
}
