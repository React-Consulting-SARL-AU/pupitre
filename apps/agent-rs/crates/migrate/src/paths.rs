use std::borrow::Cow;
use std::fmt;

use sys::path::{dir, join};

pub const DEFAULT_DIR: &str = "/etc/pupitre";
pub const DEFAULT_LEDGER: &str = "/etc/pupitre/migrations.json";
pub const DEFAULT_BACKUPS: &str = "/var/lib/pupitre/config-backups";

/// Everything the ledger owns is root-only under /etc/pupitre, so there is no mode to preserve.
pub const MODE: u32 = 0o600;

pub const DEFAULT_KEEP: usize = 5;

/// A name rather than a path, so a migration keeps its meaning when a path moves or is overridden.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Target(Cow<'static, str>);

impl Target {
    pub const INSTALL: Target = Target(Cow::Borrowed("install"));
    pub const ENV: Target = Target(Cow::Borrowed("env"));
    pub const PROJECTS: Target = Target(Cow::Borrowed("projects"));
    /// The pre-revision-1 local registry; only migration 1 reads it.
    pub const PROJECTS_CONF: Target = Target(Cow::Borrowed("projects.local.conf"));
    pub const SIGNERS: Target = Target(Cow::Borrowed("signers.json"));
    pub const LICENSE: Target = Target(Cow::Borrowed("license.json"));
    /// The licence cache's name until 2.0.0; only migration 8 reads it.
    pub const ENTITLEMENT: Target = Target(Cow::Borrowed("entitlement.json"));

    pub fn named(name: impl Into<String>) -> Target {
        Target(Cow::Owned(name.into()))
    }

    pub fn name(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paths {
    pub dir: String,
    pub ledger: String,
    pub install: String,
    pub env: String,
    pub projects: String,
    pub backups: String,
    /// The install lock, so a migration and an install never run at once; empty (tests only) means no lock.
    pub lock: String,
    /// dev's authorized_keys: a migration reads it, never writes it.
    pub keys: String,
    pub signers: String,
    /// The licence cache, under /var/lib/pupitre rather than /etc/pupitre: the daemon rewrites it on every read of the platform.
    pub license: String,
}

fn or(value: &mut String, default: &str) {
    if value.is_empty() {
        *value = default.to_string();
    }
}

impl Paths {
    pub fn resolved(&self) -> Paths {
        let mut paths = self.clone();

        or(&mut paths.dir, DEFAULT_DIR);
        or(&mut paths.ledger, DEFAULT_LEDGER);
        or(&mut paths.install, modules::DEFAULT_INSTALL_PATH);
        or(&mut paths.env, sys::env::PATH);
        or(&mut paths.projects, registry::DEFAULT_LOCAL);
        or(&mut paths.backups, DEFAULT_BACKUPS);
        or(&mut paths.keys, keys::DEFAULT_PATH);
        or(&mut paths.signers, keys::DEFAULT_SIGNERS_PATH);
        or(&mut paths.license, license::DEFAULT_CACHE_PATH);

        paths
    }

    pub fn of(&self, target: &Target) -> String {
        let resolved = self.resolved();

        match target {
            target if *target == Target::INSTALL => resolved.install,
            target if *target == Target::ENV => resolved.env,
            target if *target == Target::PROJECTS => resolved.projects,
            target if *target == Target::SIGNERS => resolved.signers,
            target if *target == Target::LICENSE => resolved.license,
            target if *target == Target::ENTITLEMENT => join(&[&dir(&resolved.license), target.name()]),
            target => join(&[&resolved.dir, target.name()]),
        }
    }
}
