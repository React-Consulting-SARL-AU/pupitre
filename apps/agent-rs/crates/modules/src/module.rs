use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use contract::{ErrorCode, FieldProblem, Login, Manifest, ServiceState, ServiceStatus};
use i18n::t;

use crate::Context;

/// Go's `error`: whatever a step, a helper or a refusal returns, read back with `downcast_ref`.
pub type Error = Box<dyn std::error::Error + Send + Sync>;

pub type Result<T> = std::result::Result<T, Error>;

pub trait Module: Send + Sync {
    fn manifest(&self) -> Manifest;
    fn check(&self, ctx: &Context) -> Result<Status>;
    fn install(&self, ctx: &Context) -> Result<()>;
    fn configure(&self, ctx: &Context) -> Result<()>;
    fn upgrade(&self, ctx: &Context) -> Result<()>;
    fn uninstall(&self, ctx: &Context) -> Result<()>;
    fn status(&self, ctx: &Context) -> Result<Status>;

    /// Only service.status asks, never a snapshot: the CLI may call its provider.
    fn account(&self) -> Option<&dyn Account> {
        None
    }

    /// Configure only lays what the binary ships, so the daemon replays it at start once Check finds the machine behind.
    fn refreshed_on_start(&self) -> bool {
        false
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        None
    }
}

pub trait Account {
    /// None means nothing to sign in to here.
    fn login(&self, ctx: &Context) -> Option<Login>;
}

pub trait Preflighter {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem>;
}

impl<M: Module + ?Sized> Module for Arc<M> {
    fn manifest(&self) -> Manifest {
        (**self).manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        (**self).check(ctx)
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        (**self).install(ctx)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        (**self).configure(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        (**self).upgrade(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        (**self).uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        (**self).status(ctx)
    }

    fn account(&self) -> Option<&dyn Account> {
        (**self).account()
    }

    fn refreshed_on_start(&self) -> bool {
        (**self).refreshed_on_start()
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        (**self).preflighter()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub installed: bool,
    pub configured: bool,
    pub version: String,
    pub versions: Vec<String>,
    pub upgradable: bool,
    pub state: ServiceState,
    pub port: i64,
    pub unit: String,
    pub path: String,
    pub credentials: BTreeMap<String, String>,
}

impl Status {
    pub fn service(&self, manifest: &Manifest) -> ServiceStatus {
        ServiceStatus {
            id: manifest.id.clone(),
            name: manifest.name.clone(),
            state: self.state,
            runs: manifest.runs,
            connection: manifest.connection.clone(),
            version: self.version.clone(),
            versions: self.versions.clone(),
            port: self.port,
            unit: self.unit.clone(),
            path: self.path.clone(),
            credentials: self.credentials.clone(),
            ..ServiceStatus::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Skipped,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepError {
    pub module: String,
    pub step: String,
    pub message: String,
    pub replay: String,
}

impl fmt::Display for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} · {} : {}", self.module, self.step, self.message)
    }
}

impl std::error::Error for StepError {}

pub fn replay(module: &str) -> String {
    format!("sudo pupitred install --only={module}")
}

pub fn not_installed(id: &str, name: &str) -> protocol::Error {
    protocol::Error::new(ErrorCode::ServiceNotFound, t!("module.notInstalled", name)).with_fix(t!("module.notInstalled.fix", id))
}
