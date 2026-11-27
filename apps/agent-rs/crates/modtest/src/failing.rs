use contract::{Manifest, Resources, ServiceState};
use modules::{Context, Module, Outcome, Result, Status};

use crate::passing::category_of;

#[derive(Clone, Debug, Default)]
pub struct Failing {
    pub id: String,
    pub requires: Vec<String>,
    pub fail_at: String,
    pub message: String,
    pub warn_with: String,
    pub panics: bool,
    pub present: bool,
}

impl Failing {
    fn step(&self, ctx: &Context, name: &str) -> Result<()> {
        ctx.step(name, || {
            if self.panics && self.fail_at == name {
                panic!("panique volontaire dans {name}");
            }

            if self.fail_at != name {
                return Ok(Outcome::Done);
            }

            if self.message.is_empty() {
                return Err(format!("deliberate failure of {name}").into());
            }

            Err(self.message.clone().into())
        })
    }
}

impl Module for Failing {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: self.id.clone(),
            category: category_of(&self.id).into(),
            name: format!("Demo {}", self.id),
            summary: "Demonstration module whose step fails.".into(),
            requires: self.requires.clone(),
            resources: Resources { ram_mb: 16, disk_mb: 8 },
            arch: vec!["amd64".into(), "arm64".into()],
            since: "0.0.0".into(),
            ..Manifest::default()
        }
    }

    fn check(&self, _: &Context) -> Result<Status> {
        Ok(Status { installed: self.present, ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        self.step(ctx, "prepare")?;

        self.step(ctx, "install-package")
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        if !self.warn_with.is_empty() {
            ctx.warn(&self.warn_with);
        }

        self.step(ctx, "write-config")?;

        self.step(ctx, "enable-service")
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        self.step(ctx, "upgrade-package")?;

        self.configure(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        self.step(ctx, "stop-service")?;

        self.step(ctx, "remove-package")
    }

    fn status(&self, _: &Context) -> Result<Status> {
        Ok(Status { installed: self.present, state: ServiceState::Failed, ..Status::default() })
    }
}
