use std::sync::LazyLock;

use gocompat::json::{self, nullable};
use i18n::t;
use modules::{Context, Outcome, Result, download};
use regex::Regex;
use runtime::shell::USER;
use serde::Deserialize;
use sys::{Command, file};

use super::PROGRAM;

/// GitHub's release document names the version and each asset's SHA-256; a CPU without AVX2 gets the baseline build.
const RELEASE_URL: &str = "https://api.github.com/repos/anomalyco/opencode/releases/latest";
const CPU_INFO: &str = "/proc/cpuinfo";

pub const BIN_PATH: &str = "/home/dev/.local/bin/opencode";
pub(super) const DATA_DIR: &str = "/home/dev/.local/share/opencode";
pub(super) const POINTER_PATH: &str = "/home/dev/.local/share/opencode/pupitre-release.txt";

static VERSION_SHAPE: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^\d+\.\d+\.\d+(-\S+)?$"));

#[derive(Default, Deserialize)]
struct Release {
    #[serde(rename = "tag_name", default, deserialize_with = "nullable")]
    tag: String,
    #[serde(default, deserialize_with = "nullable")]
    assets: Vec<Asset>,
}

#[derive(Default, Deserialize)]
struct Asset {
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    digest: String,
    #[serde(rename = "browser_download_url", default, deserialize_with = "nullable")]
    url: String,
}

struct Build {
    version: String,
    url: String,
    checksum: String,
}

fn asset_name(ctx: &Context) -> String {
    if cfg!(target_arch = "aarch64") {
        return format!("{PROGRAM}-linux-arm64.tar.gz");
    }

    let flags = file::read(ctx, CPU_INFO).unwrap_or_default();
    if !flags.windows(4).any(|window| window == b"avx2") {
        return format!("{PROGRAM}-linux-x64-baseline.tar.gz");
    }

    format!("{PROGRAM}-linux-x64.tar.gz")
}

pub(super) fn installed_version(ctx: &Context) -> String {
    if !file::exists(ctx, BIN_PATH) {
        return String::new();
    }

    file::read(ctx, POINTER_PATH).map(|raw| String::from_utf8_lossy(&raw).trim().to_string()).unwrap_or_default()
}

fn latest(ctx: &Context) -> Result<Build> {
    let raw = download::text(ctx, RELEASE_URL)?;

    let Ok(parsed) = json::unmarshal::<Option<Release>>(raw.as_bytes()) else {
        return Err(t!("modules.opencode.version_unreadable", first(&raw)).into());
    };

    let parsed = parsed.unwrap_or_default();
    let version = parsed.tag.strip_prefix('v').unwrap_or(&parsed.tag);
    if !VERSION_SHAPE.is_match(version) {
        return Err(t!("modules.opencode.version_unreadable", parsed.tag.clone()).into());
    }

    let name = asset_name(ctx);

    let Some(asset) = parsed.assets.iter().find(|asset| asset.name == name) else {
        return Err(t!("modules.opencode.asset_missing", name, parsed.tag.clone()).into());
    };

    let checksum = asset.digest.strip_prefix("sha256:").unwrap_or(&asset.digest);
    if checksum.len() != 64 {
        return Err(t!("modules.download.checksum_unpublished", name, parsed.tag.clone()).into());
    }

    Ok(Build { version: version.to_string(), url: asset.url.clone(), checksum: checksum.to_string() })
}

fn first(raw: &str) -> &str {
    raw.trim().split('\n').next().unwrap_or_default()
}

fn install_build(ctx: &Context, wanted: &Build) -> Result<()> {
    let staged = download::verified(ctx, &format!("{PROGRAM}-{}.tar.gz", wanted.version), &wanted.url, &wanted.checksum)?;
    let unpacked = format!("{}/{PROGRAM}-{}", download::DIR, wanted.version);

    let installed = install_unpacked(ctx, &staged.path, &unpacked, &wanted.version);
    let _ = sys::exec(ctx, Command::new(&["rm", "-rf", &unpacked]));

    installed
}

fn install_unpacked(ctx: &Context, staged: &str, unpacked: &str, version: &str) -> Result<()> {
    ctx.sys().mkdir_all(unpacked, 0o700)?;
    download::extract(ctx, staged, unpacked, 0, "")?;

    let binary = format!("{unpacked}/{PROGRAM}");
    if !file::exists(ctx, &binary) {
        return Err(t!("modules.opencode.missing_after_install", version, unpacked).into());
    }

    download::install(ctx, &binary, BIN_PATH, 0o755, USER)?;

    record(ctx, version)
}

fn record(ctx: &Context, version: &str) -> Result<()> {
    file::mkdir_owned(ctx, DATA_DIR, USER, USER, 0o755)?;
    file::write_atomic(ctx, POINTER_PATH, format!("{version}\n").as_bytes(), 0o644)?;
    file::chown(ctx, POINTER_PATH, USER, USER)?;

    Ok(())
}

pub(super) fn install_cli(ctx: &Context) -> Result<()> {
    ctx.step("install-cli", || {
        if !installed_version(ctx).is_empty() {
            return Ok(Outcome::Skipped);
        }

        install_build(ctx, &latest(ctx)?)?;

        Ok(Outcome::Done)
    })
}

pub(super) fn upgrade_cli(ctx: &Context) -> Result<()> {
    ctx.step("upgrade-cli", || {
        let installed = installed_version(ctx);
        if installed.is_empty() {
            return Ok(Outcome::Skipped);
        }

        let wanted = latest(ctx)?;
        if wanted.version == installed {
            return Ok(Outcome::Skipped);
        }

        install_build(ctx, &wanted)?;

        Ok(Outcome::Done)
    })
}

pub(super) fn remove_cli(ctx: &Context) -> Result<()> {
    ctx.step("remove-cli", || {
        let mut outcome = Outcome::Skipped;

        for path in [BIN_PATH, POINTER_PATH] {
            if file::remove(ctx, path)? {
                outcome = Outcome::Done;
            }
        }

        Ok(outcome)
    })
}
