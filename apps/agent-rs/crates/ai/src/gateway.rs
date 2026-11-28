use modules::{Context, Outcome, Result};
use sys::{env, file, systemd};

/// An agent that may run as a service of its own, fed the provider keys the owner typed in the app.
pub(crate) struct Gateway {
    pub unit: &'static str,
    pub unit_path: &'static str,
    pub env_path: &'static str,
}

impl Gateway {
    /// A rewritten unit or provider file restarts a running service, so it reads the new values.
    pub fn service(&self, ctx: &Context, always_on: bool, content: &[u8], providers_changed: bool) -> Result<()> {
        if !always_on {
            return self.disable(ctx);
        }

        let mut changed = providers_changed;

        ctx.step("write-service", || {
            if file::same(ctx, self.unit_path, content) {
                return Ok(Outcome::Skipped);
            }

            changed = true;
            systemd::write_unit(ctx, self.unit, content)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("enable-service", || {
            if systemd::active(ctx, self.unit) && !changed {
                return Ok(Outcome::Skipped);
            }

            systemd::enable(ctx, self.unit)?;
            systemd::restart(ctx, self.unit)?;

            Ok(Outcome::Done)
        })
    }

    pub fn disable(&self, ctx: &Context) -> Result<()> {
        ctx.step("disable-service", || {
            if !file::exists(ctx, self.unit_path) {
                return Ok(Outcome::Skipped);
            }

            systemd::disable(ctx, self.unit)?;

            Ok(if file::remove(ctx, self.unit_path)? { Outcome::Done } else { Outcome::Skipped })
        })
    }

    pub fn remove_providers(&self, ctx: &Context) -> Result<()> {
        ctx.step("remove-providers", || Ok(if file::remove(ctx, self.env_path)? { Outcome::Done } else { Outcome::Skipped }))
    }

    pub fn forget_providers(&self, ctx: &Context, owned: fn(&str) -> bool) -> Result<()> {
        ctx.step("forget-providers", || {
            let mut forgotten = false;

            for key in env::keys(ctx)? {
                if owned(&key) {
                    forgotten = env::unset(ctx, &key)? || forgotten;
                }
            }

            Ok(if forgotten { Outcome::Done } else { Outcome::Skipped })
        })
    }
}
