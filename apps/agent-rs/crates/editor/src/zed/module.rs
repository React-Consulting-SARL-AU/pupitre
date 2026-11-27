use contract::{Manifest, ServiceState};
use i18n::t;
use modules::download::{self, GitHubRelease};
use modules::{Context, Outcome, Result, Status};
use runtime::{home_path, shell};
use sys::{Command, curl_redirect, exec, file};

use super::manifest::manifest;

/// Zed looks here, by channel and exact client version, before uploading or downloading a server itself.
pub const SERVER_DIR: &str = home_path!("/.zed_server");

pub(super) const POINTER_PATH: &str = home_path!("/.zed_server/pupitre-release.txt");
const BINARY_NAME: &str = "zed-remote-server-stable-";

pub(super) const LATEST: &str = "latest";
const RELEASE_URL: &str = "https://zed.dev/api/releases/stable";

/// Zed publishes no checksum, so the archive is checked against GitHub's digest of the release asset.
const RELEASE: GitHubRelease =
    GitHubRelease { repo: "zed-industries/zed", program: "zed-remote-server", checksums: "", asset: release_asset };

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        let installed = recorded(ctx);
        if installed.is_empty() || !file::exists(ctx, &binary_path(&installed)) {
            return Ok(Status::default());
        }

        Ok(Status { installed: true, configured: file::exists(ctx, POINTER_PATH), version: installed, ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ensure_server(ctx, pinned)?;

        Ok(())
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let version = pinned(ctx)?;

        record(ctx, &version)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        let previous = recorded(ctx);

        let version = ensure_server(ctx, resolve)?;

        ctx.step("remove-previous-server", || {
            if previous.is_empty() || previous == version {
                return Ok(Outcome::Skipped);
            }

            let removed = file::remove(ctx, &binary_path(&previous))?;

            Ok(if removed { Outcome::Done } else { Outcome::Skipped })
        })?;

        record(ctx, &version)
    }

    /// Only the recorded server goes; another version the client put there is not ours to remove.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        let installed = recorded(ctx);

        ctx.step("remove-remote-server", || {
            if installed.is_empty() {
                return Ok(Outcome::Skipped);
            }

            let removed = file::remove(ctx, &binary_path(&installed))?;

            Ok(if removed { Outcome::Done } else { Outcome::Skipped })
        })?;

        ctx.step("forget-release", || {
            let removed = file::remove(ctx, POINTER_PATH)?;

            Ok(if removed { Outcome::Done } else { Outcome::Skipped })
        })
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Unknown };

        Ok(status)
    }
}

fn ensure_server(ctx: &Context, choose: fn(&Context) -> Result<String>) -> Result<String> {
    let mut version = String::new();

    ctx.step("install-remote-server", || {
        version = choose(ctx)?;

        if file::exists(ctx, &binary_path(&version)) {
            return Ok(Outcome::Skipped);
        }

        install_server(ctx, &version)?;

        Ok(Outcome::Done)
    })?;

    Ok(version)
}

fn install_server(ctx: &Context, version: &str) -> Result<()> {
    let binary = binary_path(version);

    file::mkdir_owned(ctx, SERVER_DIR, shell::USER, shell::USER, 0o755)?;

    let expected = RELEASE.digest(ctx, version, &release_asset(version))?;

    let staged = download::verified(ctx, &format!("{BINARY_NAME}{version}.gz"), &asset_url(version), &expected)?;

    exec(ctx, Command::new(&["gunzip", "-f", &staged.path]))?;

    let plain = staged.path.strip_suffix(".gz").unwrap_or(&staged.path).to_string();
    let installed = download::install(ctx, &plain, &binary, 0o755, shell::USER);
    let _ = file::remove(ctx, &plain);
    installed?;

    if !file::exists(ctx, &binary) {
        return Err(t!("modules.zed.missing_after_download", version, SERVER_DIR).into());
    }

    Ok(())
}

fn record(ctx: &Context, version: &str) -> Result<()> {
    ctx.step("record-release", || {
        let content = format!("{version}\n");
        if file::same(ctx, POINTER_PATH, content.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        file::write_atomic(ctx, POINTER_PATH, content.as_bytes(), 0o644)?;
        file::chown(ctx, POINTER_PATH, shell::USER, shell::USER)?;

        Ok(Outcome::Done)
    })
}

pub(super) fn binary_path(version: &str) -> String {
    format!("{SERVER_DIR}/{BINARY_NAME}{version}")
}

fn recorded(ctx: &Context) -> String {
    file::read(ctx, POINTER_PATH).map(|raw| String::from_utf8_lossy(&raw).trim().to_string()).unwrap_or_default()
}

/// With latest asked, a replay keeps the version on the machine; only upgrade fetches a newer one.
fn pinned(ctx: &Context) -> Result<String> {
    let kept = recorded(ctx);
    if !kept.is_empty() && wanted(ctx) == LATEST && file::exists(ctx, &binary_path(&kept)) {
        return Ok(kept);
    }

    resolve(ctx)
}

fn wanted(ctx: &Context) -> String {
    let chosen = ctx.string("version");
    let chosen = chosen.trim();

    if chosen.is_empty() { LATEST.into() } else { chosen.into() }
}

/// Only the first redirect, to the GitHub release, names the version; GitHub's next hop names nothing.
fn resolve(ctx: &Context) -> Result<String> {
    let chosen = wanted(ctx);
    if chosen != LATEST {
        return Ok(chosen.strip_prefix('v').unwrap_or(&chosen).to_string());
    }

    let out = exec(ctx, Command::new(&curl_redirect(&asset_url(LATEST))))?;

    let version = version_of(&out.stdout);
    if version.is_empty() {
        return Err(t!("modules.zed.version_unreadable", out.stdout.trim()).into());
    }

    Ok(version)
}

fn version_of(redirect: &str) -> String {
    redirect
        .trim()
        .split('/')
        .find(|segment| segment.starts_with('v') && segment.contains('.'))
        .map(|segment| segment[1..].to_string())
        .unwrap_or_default()
}

fn asset_url(version: &str) -> String {
    format!("{RELEASE_URL}/{version}/zed-remote-server-linux-{}.gz", platform())
}

fn release_asset(_version: &str) -> String {
    format!("zed-remote-server-linux-{}.gz", platform())
}

pub(super) fn platform() -> &'static str {
    if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" }
}
