use modules::{Context, Result, download};
use sys::{Command, file};

use crate::agents::HEADLESS_DIR;

pub(super) const HEADLESS_VERSION: &str = "155.0.8059.39";
pub(super) const HEADLESS_URL: &str =
    "https://storage.googleapis.com/chrome-for-testing-public/155.0.8059.39/linux-arm64/chrome-headless-shell-linux-arm64.zip";
pub(super) const HEADLESS_ARCHIVE: &str = "chrome-headless-shell-linux-arm64.zip";

pub(super) const HEADLESS_BINARY: &str = "/opt/chrome-headless-shell/chrome-headless-shell-linux-arm64/chrome-headless-shell";
pub(super) const HEADLESS_VERSION_PATH: &str = "/opt/chrome-headless-shell/VERSION";

/// Pinned beside the version: Chrome for Testing publishes no checksum, so the agent carries the one it was released with.
pub(super) const HEADLESS_DIGEST: &str = "9fb86f7c0b2734c5febc0bbb4e85f37da43553f3f8a7970949828c5713e87e94";

pub(super) fn headless_installed(ctx: &Context) -> String {
    if !file::exists(ctx, HEADLESS_BINARY) {
        return String::new();
    }

    file::read(ctx, HEADLESS_VERSION_PATH).map(|raw| String::from_utf8_lossy(&raw).trim().to_string()).unwrap_or_default()
}

/// The folder is replaced whole, so a version never runs beside the files of another.
pub(super) fn install_headless(ctx: &Context, digest: &str) -> Result<()> {
    let staged = download::verified(ctx, HEADLESS_ARCHIVE, HEADLESS_URL, digest)?;

    remove_headless(ctx)?;
    ctx.sys().mkdir_all(HEADLESS_DIR, 0o755)?;
    sys::exec(ctx, Command::new(&["unzip", "-q", "-o", &staged.path, "-d", HEADLESS_DIR]))?;
    file::write_atomic(ctx, HEADLESS_VERSION_PATH, format!("{HEADLESS_VERSION}\n").as_bytes(), 0o644)?;

    Ok(())
}

pub(super) fn remove_headless(ctx: &Context) -> Result<()> {
    sys::exec(ctx, Command::new(&["rm", "-rf", HEADLESS_DIR]))?;

    Ok(())
}
