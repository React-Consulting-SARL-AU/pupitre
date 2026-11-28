use std::collections::BTreeMap;
use std::sync::LazyLock;

use gocompat::json::{self, nullable};
use i18n::t;
use modules::{Context, Outcome, Result};
use regex::Regex;
use runtime::shell::USER;
use serde::Deserialize;
use sys::{Command, curl_file, curl_text, file, user};

use super::PROGRAM;
use crate::path::base;

/// The native binary, as Anthropic's installer takes it: the npm package installs in a postinstall script mise never runs.
const RELEASES_URL: &str = "https://downloads.claude.ai/claude-code-releases";
pub(super) const DOWNLOADS_DIR: &str = "/home/dev/.claude/downloads";
pub const BIN_PATH: &str = "/home/dev/.local/bin/claude";
pub(super) const VERSIONS_DIR: &str = "/home/dev/.local/share/claude";

static VERSION_SHAPE: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^\d+\.\d+\.\d+(-\S+)?$"));

#[derive(Default, Deserialize)]
struct ReleaseManifest {
    #[serde(default, deserialize_with = "nullable")]
    platforms: BTreeMap<String, Option<Build>>,
}

#[derive(Default, Deserialize)]
struct Build {
    #[serde(default, deserialize_with = "nullable")]
    checksum: String,
}

pub(super) fn platform() -> &'static str {
    if cfg!(target_arch = "aarch64") { "linux-arm64" } else { "linux-x64" }
}

/// Reading the version off the link costs a millisecond where starting the CLI costs a second, on every snapshot.
pub(super) fn installed_version(ctx: &Context) -> String {
    if !file::exists(ctx, BIN_PATH) {
        return String::new();
    }

    let version = linked_version(ctx);
    if !version.is_empty() {
        return version;
    }

    user::run(ctx, USER, &[PROGRAM, "--version"]).ok().and_then(|out| out.split_whitespace().next().map(String::from)).unwrap_or_default()
}

fn linked_version(ctx: &Context) -> String {
    let Ok(out) = sys::exec(ctx, Command::new(&["readlink", BIN_PATH])) else {
        return String::new();
    };

    let version = base(out.stdout.trim());
    if !VERSION_SHAPE.is_match(version) {
        return String::new();
    }

    version.to_string()
}

fn fetch(ctx: &Context, url: &str) -> Result<String> {
    Ok(user::run(ctx, USER, &curl_text(&[url]))?.trim().to_string())
}

fn latest_version(ctx: &Context) -> Result<String> {
    let version = fetch(ctx, &format!("{RELEASES_URL}/latest"))?;

    if !VERSION_SHAPE.is_match(&version) {
        return Err(t!("modules.claude.version_unreadable", version).into());
    }

    Ok(version)
}

fn expected_checksum(ctx: &Context, version: &str) -> Result<String> {
    let raw = fetch(ctx, &format!("{RELEASES_URL}/{version}/manifest.json"))?;

    let parsed = json::unmarshal::<Option<ReleaseManifest>>(raw.as_bytes())
        .map_err(|error| t!("modules.claude.manifest_unreadable", version, error.to_string()))?
        .unwrap_or_default();

    let checksum = parsed.platforms.get(platform()).and_then(Option::as_ref).map(|build| build.checksum.to_lowercase()).unwrap_or_default();
    if checksum.len() != 64 {
        return Err(t!("modules.claude.build_missing", platform(), version).into());
    }

    Ok(checksum)
}

fn checksum_of(ctx: &Context, path: &str) -> Result<String> {
    let out = user::run(ctx, USER, &["sha256sum", path])?;

    match out.split_whitespace().next() {
        Some(digest) => Ok(digest.to_lowercase()),
        None => Err(t!("modules.download.checksum_missing", path).into()),
    }
}

fn install_version(ctx: &Context, version: &str) -> Result<()> {
    let checksum = expected_checksum(ctx, version)?;

    file::mkdir_owned(ctx, DOWNLOADS_DIR, USER, USER, 0o755)?;

    let path = format!("{DOWNLOADS_DIR}/{PROGRAM}-{version}-{}", platform());
    let url = format!("{RELEASES_URL}/{version}/{}/{PROGRAM}", platform());

    user::run(ctx, USER, &curl_file(&path, &url))?;

    let installed = install_download(ctx, version, &path, &checksum);
    let _ = user::run(ctx, USER, &["rm", "-f", &path]);

    installed
}

fn install_download(ctx: &Context, version: &str, path: &str, checksum: &str) -> Result<()> {
    let actual = checksum_of(ctx, path)?;
    if actual != checksum {
        return Err(t!("modules.claude.checksum_mismatch", version, actual).into());
    }

    user::run(ctx, USER, &["chmod", "0755", path])?;
    user::run(ctx, USER, &[path, "install"])?;

    if !file::exists(ctx, BIN_PATH) {
        return Err(t!("modules.claude.missing_after_install", BIN_PATH, version).into());
    }

    Ok(())
}

pub(super) fn install_cli(ctx: &Context) -> Result<()> {
    ctx.step("install-cli", || {
        if file::exists(ctx, BIN_PATH) {
            return Ok(Outcome::Skipped);
        }

        let version = latest_version(ctx)?;
        install_version(ctx, &version)?;

        Ok(Outcome::Done)
    })
}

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

        Ok(Outcome::Done)
    })
}

pub(super) fn remove_cli(ctx: &Context) -> Result<()> {
    ctx.step("remove-cli", || {
        if !file::exists(ctx, BIN_PATH) && !file::exists(ctx, VERSIONS_DIR) {
            return Ok(Outcome::Skipped);
        }

        user::run(ctx, USER, &["rm", "-rf", BIN_PATH, VERSIONS_DIR])?;

        Ok(Outcome::Done)
    })
}
