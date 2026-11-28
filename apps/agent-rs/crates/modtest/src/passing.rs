use std::cell::Cell;
use std::collections::BTreeMap;

use contract::{FIELD_NUMBER, FIELD_SECRET, FIELD_SELECT, Field, Manifest, Resources, ServiceState};
use gocompat::json::Value;
use modules::{Context, Module, Outcome, Result, Status};
use sys::{apt, env, file, systemd};

pub const VERSION_FIELD: &str = "version";
pub const DEFAULT_VERSION: &str = "1";
pub const OTHER_VERSION: &str = "2";

const CONFIG_DIR: &str = "/etc/pupitre/demo";

#[derive(Clone, Debug, Default)]
pub struct Passing {
    pub id: String,
    pub requires: Vec<String>,
    pub conflicts: Vec<String>,
    pub package: String,
    pub unit: String,
    pub env_key: String,
    pub port: i64,
    pub mandatory: bool,
    pub connection: String,
    /// A required field without a default is what a real core module asks.
    pub asks: Vec<Field>,
    /// The package follows the chosen version, like a database's: a Check on the manifest default misses the install.
    pub versioned: bool,
}

impl Passing {
    pub fn new(id: &str) -> Passing {
        Passing { id: id.to_string(), ..Passing::default() }
    }

    fn config_path(&self) -> String {
        format!("{CONFIG_DIR}/{}.conf", self.id)
    }

    fn name(&self) -> String {
        if self.package.is_empty() { self.id.replace('.', "-") } else { self.package.clone() }
    }

    fn pkg(&self, ctx: &Context) -> String {
        if self.versioned { format!("{}-{}", self.name(), ctx.string(VERSION_FIELD)) } else { self.name() }
    }

    pub fn package_at(&self, version: &str) -> String {
        format!("{}-{version}", self.name())
    }

    fn config(&self, ctx: &Context) -> Vec<u8> {
        format!("port={}\n", ctx.string("port")).into_bytes()
    }
}

impl Module for Passing {
    fn manifest(&self) -> Manifest {
        let mut fields = vec![Field {
            key: "port".into(),
            kind: FIELD_NUMBER.into(),
            label: "Port".into(),
            default: Some(Value::from(8080)),
            ..Field::default()
        }];

        if !self.env_key.is_empty() {
            fields.push(Field {
                key: "password".into(),
                kind: FIELD_SECRET.into(),
                label: "Mot de passe".into(),
                required: true,
                generate: true,
                ..Field::default()
            });
        }

        if self.versioned {
            fields.push(Field {
                key: VERSION_FIELD.into(),
                kind: FIELD_SELECT.into(),
                label: "Version".into(),
                default: Some(Value::from(DEFAULT_VERSION)),
                options: Some(vec![DEFAULT_VERSION.into(), OTHER_VERSION.into()]),
                ..Field::default()
            });
        }

        fields.extend(self.asks.iter().cloned());

        Manifest {
            id: self.id.clone(),
            category: category_of(&self.id).into(),
            name: format!("Demo {}", self.id),
            summary: "Demonstration module that succeeds.".into(),
            requires: self.requires.clone(),
            conflicts: self.conflicts.clone(),
            resources: Resources { ram_mb: 16, disk_mb: 8 },
            arch: vec!["amd64".into(), "arm64".into()],
            fields,
            // Like a real module holding a process, a demo runs exactly when it carries a unit.
            runs: !self.unit.is_empty(),
            connection: self.connection.clone(),
            mandatory: self.mandatory,
            since: "0.0.0".into(),
        }
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        let pkg = self.pkg(ctx);
        if !apt::installed(ctx, &pkg) {
            return Ok(Status::default());
        }

        let version = apt::version(ctx, &pkg)?;

        Ok(Status { installed: true, version, configured: file::exists(ctx, &self.config_path()), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("install-package", || {
            let pkg = self.pkg(ctx);
            if apt::installed(ctx, &pkg) {
                return Ok(Outcome::Skipped);
            }

            apt::install(ctx, &[pkg])?;

            Ok(Outcome::Done)
        })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let changed = Cell::new(false);

        ctx.step("write-config", || {
            let content = self.config(ctx);
            if file::same(ctx, &self.config_path(), &content) {
                return Ok(Outcome::Skipped);
            }

            ctx.sys().mkdir_all(CONFIG_DIR, 0o700)?;
            changed.set(true);
            file::write_atomic(ctx, &self.config_path(), &content, 0o640)?;

            Ok(Outcome::Done)
        })?;

        if !self.env_key.is_empty() {
            ctx.step("store-password", || {
                let stored = env::set(ctx, &self.env_key, &ctx.secret("password"))?;

                Ok(if stored { Outcome::Done } else { Outcome::Skipped })
            })?;
        }

        if self.unit.is_empty() {
            return Ok(());
        }

        ctx.step("enable-service", || {
            if systemd::active(ctx, &self.unit) && !changed.get() {
                return Ok(Outcome::Skipped);
            }

            systemd::enable(ctx, &self.unit)?;
            systemd::restart(ctx, &self.unit)?;

            Ok(Outcome::Done)
        })
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-package", || {
            let upgraded = apt::upgrade(ctx, &self.pkg(ctx))?;

            Ok(if upgraded { Outcome::Done } else { Outcome::Skipped })
        })?;

        self.configure(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        if !self.unit.is_empty() {
            ctx.step("stop-service", || {
                if !systemd::active(ctx, &self.unit) {
                    return Ok(Outcome::Skipped);
                }

                systemd::disable(ctx, &self.unit)?;

                Ok(Outcome::Done)
            })?;
        }

        ctx.step("remove-package", || {
            let pkg = self.pkg(ctx);
            if !apt::installed(ctx, &pkg) {
                return Ok(Outcome::Skipped);
            }

            apt::remove(ctx, &[pkg])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-config", || {
            let removed = file::remove(ctx, &self.config_path())?;

            Ok(if removed { Outcome::Done } else { Outcome::Skipped })
        })?;

        if self.env_key.is_empty() {
            return Ok(());
        }

        ctx.step("forget-password", || {
            let removed = env::unset(ctx, &self.env_key)?;

            Ok(if removed { Outcome::Done } else { Outcome::Skipped })
        })
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.port = self.port;
        status.unit = self.unit.clone();
        status.state = ServiceState::Unknown;

        if !self.unit.is_empty() {
            status.state = systemd::state(ctx, &self.unit);
        }

        if !self.env_key.is_empty() {
            status.credentials = BTreeMap::from([("Mot de passe".to_string(), self.env_key.clone())]);
        }

        Ok(status)
    }
}

pub(crate) fn category_of(id: &str) -> &str {
    let prefix = id.split_once('.').map_or(id, |(prefix, _)| prefix);

    match prefix {
        "db" => "database",
        "core" | "runtime" | "ai" | "editor" | "exposure" | "tool" => prefix,
        _ => "tool",
    }
}

#[cfg(test)]
mod tests;
