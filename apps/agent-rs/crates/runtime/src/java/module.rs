use contract::{Manifest, ServiceState};
use i18n::t;
use modules::{Context, Outcome, Result, Status};
use sys::file;

use super::ID;
use super::gradle::{gradle_properties, heap_mb};
use super::manifest::manifest;
use crate::mise;
use crate::shell::{self, LOCAL_BIN, MISE_SHIMS};

pub(super) const GRADLE_DIR: &str = crate::home_path!("/.gradle");
pub(super) const GRADLE_PATH: &str = crate::home_path!("/.gradle/gradle.properties");

/// Resolved as each shell opens, so gradlew in a project pinned to another major finds that JDK, not the default.
const JAVA_HOME_LINE: &str = "export JAVA_HOME=\"$(mise where java 2>/dev/null)\"\n";

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !mise::present(ctx) {
            return Ok(Status::default());
        }

        let held = mise::JAVA.held(ctx);
        if held.is_empty() {
            return Ok(Status::default());
        }

        Ok(Status {
            installed: true,
            configured: shell::has_block(ctx, ID) && file::has_block(ctx, GRADLE_PATH, ID),
            version: mise::JAVA.describe(ctx),
            versions: held,
            ..Status::default()
        })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        mise::ensure(ctx)?;
        mise::JAVA.install(ctx)?;

        Ok(())
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        shell::ensure_block(ctx, "write-shell-env", ID, block(&home(ctx)).as_bytes())?;

        ctx.step("write-gradle-properties", || {
            if !file::exists(ctx, GRADLE_DIR) {
                ctx.sys().mkdir_all(GRADLE_DIR, 0o755)?;
                file::chown(ctx, GRADLE_DIR, shell::USER, shell::USER)?;
            }

            if !file::ensure_block(ctx, GRADLE_PATH, ID, gradle_properties(heap_mb(ctx)).as_bytes())? {
                return Ok(Outcome::Skipped);
            }

            file::chown(ctx, GRADLE_PATH, shell::USER, shell::USER)?;

            Ok(Outcome::Done)
        })
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        mise::JAVA.upgrade(ctx)?;

        self.configure(ctx)
    }

    /// The Gradle caches and whatever the client added to gradle.properties stay; only this module's block goes.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        shell::remove_block(ctx, "remove-shell-env", ID)?;

        ctx.step("remove-gradle-properties", || {
            let removed = file::remove_block(ctx, GRADLE_PATH, ID)?;

            Ok(if removed { Outcome::Done } else { Outcome::Skipped })
        })?;

        mise::JAVA.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Unknown };

        Ok(status)
    }
}

fn home(ctx: &Context) -> String {
    let resolved = mise::where_installed(ctx, "java");
    if resolved.is_empty() {
        ctx.warn(&t!("warn.java.home.missing"));
    }

    resolved
}

fn block(java_home: &str) -> String {
    let mut content = shell::path_lines(&[LOCAL_BIN, MISE_SHIMS]);
    if !java_home.is_empty() {
        content.push_str(JAVA_HOME_LINE);
    }

    content
}
