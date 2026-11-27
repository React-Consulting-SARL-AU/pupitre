use contract::{Manifest, ServiceState};
use i18n::t;
use modules::{Context, Outcome, Result, Status};
use sys::{apt, file, user};

use super::ID;
use super::manifest::manifest;
use crate::mise;
use crate::shell::{self, LOCAL_BIN, MISE_SHIMS};

pub(super) const INI_DIR: &str = crate::home_path!("/.config/php/conf.d");
pub(super) const INI_PATH: &str = crate::home_path!("/.config/php/conf.d/99-pupitre.ini");

const DEFAULT_MEMORY_LIMIT: &str = "512M";

/// mise compiles PHP (always on arm64) with gd, intl and zlib, so their headers are required; libpq-dev lets pdo_pgsql build.
const BUILD_DEPENDENCIES: [&str; 16] = [
    "build-essential",
    "autoconf",
    "bison",
    "re2c",
    "pkg-config",
    "libxml2-dev",
    "libsqlite3-dev",
    "libcurl4-openssl-dev",
    "libonig-dev",
    "libzip-dev",
    "libssl-dev",
    "libreadline-dev",
    "zlib1g-dev",
    "libgd-dev",
    "libicu-dev",
    "libpq-dev",
];

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !mise::present(ctx) {
            return Ok(Status::default());
        }

        let held = mise::PHP.held(ctx);
        if held.is_empty() {
            return Ok(Status::default());
        }

        Ok(Status {
            installed: true,
            configured: shell::has_block(ctx, ID),
            version: mise::PHP.describe(ctx),
            versions: held,
            ..Status::default()
        })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("install-build-dependencies", || {
            let missing = apt::missing(ctx, &BUILD_DEPENDENCIES);
            if missing.is_empty() {
                return Ok(Outcome::Skipped);
            }

            apt::install(ctx, &missing)?;

            Ok(Outcome::Done)
        })?;

        mise::ensure(ctx)?;
        mise::PHP.install(ctx)?;

        if !ctx.bool("composer") {
            return ctx.step("install-composer", || Ok(Outcome::Skipped));
        }

        // mise dropped composer from its registry; the php runtime already ships a verified composer shim, so this only checks it.
        ctx.step("install-composer", || {
            if user::run(ctx, shell::USER, &["composer", "--version"]).is_err() {
                return Err(t!("modules.php.composer_missing").into());
            }

            Ok(Outcome::Skipped)
        })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        ctx.step("write-php-ini", || {
            let content = ini(&memory_limit(ctx));
            if file::same(ctx, INI_PATH, content.as_bytes()) {
                return Ok(Outcome::Skipped);
            }

            file::mkdir_owned(ctx, INI_DIR, shell::USER, shell::USER, 0o755)?;
            file::write_atomic(ctx, INI_PATH, content.as_bytes(), 0o644)?;
            file::chown(ctx, INI_PATH, shell::USER, shell::USER)?;

            Ok(Outcome::Done)
        })?;

        shell::ensure_block(ctx, "write-shell-env", ID, block().as_bytes())
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        mise::PHP.upgrade(ctx)?;

        self.configure(ctx)
    }

    /// The build dependencies stay: other things on the machine may lean on them.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        shell::remove_block(ctx, "remove-shell-env", ID)?;

        ctx.step("remove-php-ini", || {
            let removed = file::remove(ctx, INI_PATH)?;

            Ok(if removed { Outcome::Done } else { Outcome::Skipped })
        })?;

        mise::PHP.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Unknown };

        Ok(status)
    }
}

/// PHP reads a shorthand by its last letter alone: 512MB is 512 bytes to it, so a trailing B is dropped with a warning.
fn memory_limit(ctx: &Context) -> String {
    let chosen = ctx.string("memory_limit");
    let chosen = chosen.trim();
    if chosen.is_empty() {
        return DEFAULT_MEMORY_LIMIT.into();
    }

    let normalised = chosen.trim_end_matches(['B', 'b']);
    if normalised == chosen || !normalised.as_bytes().last().is_some_and(|unit| b"KkMmGg".contains(unit)) {
        return chosen.into();
    }

    ctx.warn(&t!("warn.php.memory_limit.normalised", chosen, normalised));

    normalised.into()
}

fn ini(limit: &str) -> String {
    format!("memory_limit = {limit}\ndate.timezone = UTC\n")
}

/// PHP_INI_SCAN_DIR keeps our file additive: the ini mise's build ships stays in place, ours is read after it.
fn block() -> String {
    shell::path_lines(&[LOCAL_BIN, MISE_SHIMS]) + &shell::export("PHP_INI_SCAN_DIR", &format!(":{INI_DIR}"))
}
