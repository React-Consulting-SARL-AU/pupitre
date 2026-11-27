use std::sync::LazyLock;

use i18n::t;
use modules::{Context, Outcome, Result, download};
use regex::Regex;
use runtime::shell::USER;
use sys::{file, user};

use super::PROGRAM;
use crate::path::{base, dir};

/// The version is read off the installer script, never run; with no checksum published, TLS alone vouches for the tarball.
const INSTALLER_URL: &str = "https://cursor.com/install";
const DOWNLOADS_URL: &str = "https://downloads.cursor.com/lab";
const ARCHIVE_NAME: &str = "agent-cli-package.tar.gz";

const BIN_DIR: &str = "/home/dev/.local/bin";
pub const BIN_PATH: &str = "/home/dev/.local/bin/agent";
pub const LEGACY_PATH: &str = "/home/dev/.local/bin/cursor-agent";
const VERSIONS_DIR: &str = "/home/dev/.local/share/cursor-agent/versions";

static VERSION_SHAPE: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^\d{4}\.\d{2}\.\d{2}-[0-9a-f]+$"));
static SCRIPTED_URL: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r#"downloads\.cursor\.com/lab/([^/"\s]+)/"#));

fn platform() -> &'static str {
    if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" }
}

fn version_dir(version: &str) -> String {
    format!("{VERSIONS_DIR}/{version}")
}

pub(super) fn binary_path(version: &str) -> String {
    format!("{}/{PROGRAM}", version_dir(version))
}

fn archive_url(version: &str) -> String {
    format!("{DOWNLOADS_URL}/{version}/linux/{}/{ARCHIVE_NAME}", platform())
}

/// Reading the version off the link costs nothing where starting the CLI costs a second.
pub(super) fn installed_version(ctx: &Context) -> String {
    let Ok(out) = user::run(ctx, USER, &["readlink", LEGACY_PATH]) else {
        return String::new();
    };

    let target = out.trim();
    let version = dir(target);
    let version = base(&version);

    if !VERSION_SHAPE.is_match(version) || !file::exists(ctx, target) {
        return String::new();
    }

    version.to_string()
}

fn latest_version(ctx: &Context) -> Result<String> {
    let script = download::text(ctx, INSTALLER_URL)?;

    match SCRIPTED_URL.captures(&script).and_then(|found| found.get(1)) {
        Some(version) if VERSION_SHAPE.is_match(version.as_str()) => Ok(version.as_str().to_string()),
        _ => Err(t!("modules.cursor.version_unreadable").into()),
    }
}

fn install_version(ctx: &Context, version: &str) -> Result<()> {
    let dir = version_dir(version);

    file::mkdir_owned(ctx, &dir, USER, USER, 0o755)?;

    let staged = download::fetch(ctx, &format!("{PROGRAM}-{version}.tar.gz"), &archive_url(version))?;
    download::extract(ctx, &staged.path, &dir, 1, USER)?;

    if !file::exists(ctx, &binary_path(version)) {
        return Err(t!("modules.cursor.missing_after_install", version, dir).into());
    }

    link(ctx, version)
}

fn link(ctx: &Context, version: &str) -> Result<()> {
    file::mkdir_owned(ctx, BIN_DIR, USER, USER, 0o755)?;

    for name in [BIN_PATH, LEGACY_PATH] {
        user::run(ctx, USER, &["ln", "-sfn", &binary_path(version), name])?;
    }

    Ok(())
}

pub(super) fn install_cli(ctx: &Context) -> Result<()> {
    ctx.step("install-cli", || {
        if !installed_version(ctx).is_empty() {
            return Ok(Outcome::Skipped);
        }

        let version = latest_version(ctx)?;
        install_version(ctx, &version)?;

        Ok(Outcome::Done)
    })
}

/// The previous version goes once the new one holds the links: never two copies of a 180 MB tool.
pub(super) fn upgrade_cli(ctx: &Context) -> Result<()> {
    ctx.step("upgrade-cli", || {
        let installed = installed_version(ctx);
        if installed.is_empty() {
            return Ok(Outcome::Skipped);
        }

        let latest = latest_version(ctx)?;
        if latest == installed {
            return Ok(Outcome::Skipped);
        }

        install_version(ctx, &latest)?;
        user::run(ctx, USER, &["rm", "-rf", &version_dir(&installed)])?;

        Ok(Outcome::Done)
    })
}

pub(super) fn remove_cli(ctx: &Context) -> Result<()> {
    ctx.step("remove-cli", || {
        if installed_version(ctx).is_empty() && !file::exists(ctx, VERSIONS_DIR) {
            return Ok(Outcome::Skipped);
        }

        user::run(ctx, USER, &["rm", "-rf", BIN_PATH, LEGACY_PATH, &dir(VERSIONS_DIR)])?;

        Ok(Outcome::Done)
    })
}
