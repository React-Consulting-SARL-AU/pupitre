use contract::{FieldProblem, Manifest, PROBLEM_CONNECTION, ServiceState};
use i18n::t;
use modules::{Context, Outcome, Preflighter, Result, Status};

use super::ID;
use super::manifest::manifest;
use super::settings::{Settings, addressable, probe, probe_prefix, refusal};

#[cfg(not(test))]
fn reach(client: s3::Client) -> s3::Client {
    client
}

#[cfg(test)]
use super::tests::reach;

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        let settings = Settings::read(ctx);
        if settings.endpoint.is_empty() || settings.bucket.is_empty() {
            return Ok(Status::default());
        }

        Ok(Status { installed: true, configured: settings.configured(), ..Status::default() })
    }

    fn install(&self, _: &Context) -> Result<()> {
        Ok(())
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        ctx.step("verify-bucket", || {
            let settings = Settings::read(ctx);
            if !addressable(&settings.endpoint, &settings.bucket, &settings.region) {
                return Err(t!("backup.storage.address", settings.endpoint).into());
            }

            if let Err(err) = probe(&reach(settings.client()), &probe_prefix(ctx, &settings)) {
                let (message, fix) = refusal(err.as_ref());

                return Err(t!("backup.storage.problem", message, fix).into());
            }

            Ok(Outcome::Done)
        })
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        self.configure(ctx)
    }

    /// Every object stays in the client's bucket; the schedule reads install.json and stops by itself.
    fn uninstall(&self, _: &Context) -> Result<()> {
        Ok(())
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.configured { ServiceState::Running } else { ServiceState::Stopped };

        Ok(status)
    }
}

/// Probes only a bucket already configured; a first install proves its bucket in the verify-bucket step.
impl Preflighter for Module {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem> {
        let settings = Settings::read(ctx);
        if !settings.configured() {
            return Vec::new();
        }

        let Err(err) = probe(&reach(settings.client()), &probe_prefix(ctx, &settings)) else {
            return Vec::new();
        };

        let (message, fix) = refusal(err.as_ref());

        vec![FieldProblem {
            module: ID.into(),
            code: PROBLEM_CONNECTION.into(),
            message: t!("backup.storage.problem", message, fix),
            ..FieldProblem::default()
        }]
    }
}
