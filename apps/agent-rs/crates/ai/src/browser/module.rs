use contract::{Manifest, ServiceState};
use i18n::t;
use modules::{Context, Outcome, Result, Status};
use sys::{Command, apt, file, systemd};

use super::headless::{HEADLESS_DIGEST, HEADLESS_VERSION, headless_installed, install_headless, remove_headless};
use super::manifest::manifest;
use crate::agents;

pub(super) const CHROME_PACKAGE: &str = "google-chrome-stable";
pub(super) const CHROMIUM_PACKAGE: &str = "chromium";

const KEY_URL: &str = "https://dl.google.com/linux/linux_signing_key.pub";
pub(super) const KEYRING_PATH: &str = "/usr/share/keyrings/google-chrome.gpg";
pub(super) const SOURCE_PATH: &str = "/etc/apt/sources.list.d/google-chrome.list";
pub(super) const SOURCE_LINE: &str =
    "deb [arch=amd64 signed-by=/usr/share/keyrings/google-chrome.gpg] https://dl.google.com/linux/chrome/deb/ stable main\n";

/// What the screenshot gallery left on a machine before 2.1.0: its service, its public address and the shot command.
pub(super) const RETIRED_UNIT: &str = "pupitre-shots";
pub(super) const RETIRED_UNIT_PATH: &str = "/etc/systemd/system/pupitre-shots.service";
pub(super) const RETIRED_EXPOSURE: &str = "/etc/pupitre/shots.env";

pub const RETIRED_LINK: &str = "/usr/local/bin/shot";

const PLAYWRIGHT_LIBRARIES: [&str; 12] = [
    "libnss3",
    "libnspr4",
    "libdrm2",
    "libxkbcommon0",
    "libxcomposite1",
    "libxdamage1",
    "libxfixes3",
    "libxrandr2",
    "libgbm1",
    "libpango-1.0-0",
    "libcairo2",
    "fonts-liberation",
];

/// Ubuntu 24.04's 64-bit time_t transition added a t64 suffix to these four; 22.04 names them without it.
const RENAMED_IN_2404: [&str; 4] = ["libatk1.0-0", "libatk-bridge2.0-0", "libcups2", "libasound2"];

pub(super) const OS_RELEASE_PATH: &str = "/etc/os-release";

/// The architecture and the pinned digest are fields so a test does not depend on the machine it runs on.
pub struct Module {
    pub arch: &'static str,
    pub digest: String,
}

impl Default for Module {
    fn default() -> Module {
        let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" };

        Module { arch, digest: HEADLESS_DIGEST.into() }
    }
}

pub(super) fn playwright_packages(ctx: &Context) -> Vec<String> {
    let suffix = if ubuntu_release(ctx).as_str() >= "24.04" { "t64" } else { "" };

    PLAYWRIGHT_LIBRARIES.iter().map(|name| name.to_string()).chain(RENAMED_IN_2404.iter().map(|name| format!("{name}{suffix}"))).collect()
}

fn ubuntu_release(ctx: &Context) -> String {
    let Ok(raw) = file::read(ctx, OS_RELEASE_PATH) else {
        return "24.04".into();
    };

    String::from_utf8_lossy(&raw)
        .split('\n')
        .find_map(|line| line.strip_prefix("VERSION_ID=").map(|value| value.trim_matches('"').to_string()))
        .unwrap_or_else(|| "24.04".into())
}

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    /// What the gallery left counts as installed: an arm64 server had it without a browser, and its upgrade must still run.
    fn check(&self, ctx: &Context) -> Result<Status> {
        let version = installed_version(ctx)?;
        let left = gallery_left(ctx);

        if version.is_empty() && !left {
            return Ok(Status::default());
        }

        Ok(Status {
            installed: true,
            configured: !version.is_empty() && !left && agents::browser_laid_everywhere(ctx),
            version,
            ..Status::default()
        })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        self.install_browser(ctx)?;

        install_playwright_libraries(ctx)
    }

    /// Every AI client already on the machine is given the browser through Playwright MCP.
    fn configure(&self, ctx: &Context) -> Result<()> {
        self.retire_gallery(ctx)?;

        agents::lay_browser_everywhere(ctx)
    }

    /// A server whose install found no browser gets one now: arm64 had none before the headless shell.
    fn upgrade(&self, ctx: &Context) -> Result<()> {
        self.install(ctx)?;

        ctx.step("upgrade-browser", || {
            let held = headless_installed(ctx);
            if !held.is_empty() {
                if held == HEADLESS_VERSION {
                    return Ok(Outcome::Skipped);
                }

                install_headless(ctx, &self.digest)?;

                return Ok(Outcome::Done);
            }

            let Some(pkg) = installed_package(ctx) else {
                return Ok(Outcome::Skipped);
            };

            Ok(if apt::upgrade(ctx, pkg)? { Outcome::Done } else { Outcome::Skipped })
        })?;

        self.configure(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        self.retire_gallery(ctx)?;

        ctx.step("remove-browser", || {
            if !headless_installed(ctx).is_empty() {
                remove_headless(ctx)?;

                return Ok(Outcome::Done);
            }

            let Some(pkg) = installed_package(ctx) else {
                return Ok(Outcome::Skipped);
            };

            apt::remove(ctx, &[pkg])?;

            Ok(Outcome::Done)
        })?;

        // The browser gone, laying it again takes playwright out of every client.
        agents::lay_browser_everywhere(ctx)?;

        agents::remove_browser_server(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Stopped };

        Ok(status)
    }

    fn refreshed_on_start(&self) -> bool {
        true
    }
}

impl Module {
    /// Ubuntu's chromium is a snap behind an apt stub that exits 0: Google's apt build on amd64, Chrome for Testing's headless shell on arm64.
    fn install_browser(&self, ctx: &Context) -> Result<()> {
        ctx.step("install-browser", || {
            if installed_package(ctx).is_some() || !headless_installed(ctx).is_empty() {
                return Ok(Outcome::Skipped);
            }

            if self.arch == "arm64" {
                if install_headless(ctx, &self.digest).is_err() {
                    ctx.warn(&t!("warn.browser.none"));

                    return Ok(Outcome::Skipped);
                }

                return Ok(Outcome::Done);
            }

            if add_google_repository(ctx).is_ok() && apt::install(ctx, &[CHROME_PACKAGE]).is_ok() {
                return Ok(Outcome::Done);
            }

            if apt::install(ctx, &[CHROMIUM_PACKAGE]).is_err() || !apt::installed(ctx, CHROMIUM_PACKAGE) {
                ctx.warn(&t!("warn.browser.none"));

                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })
    }

    /// ~/shots holds the client's earlier captures: it is theirs, and stays.
    fn retire_gallery(&self, ctx: &Context) -> Result<()> {
        ctx.step("retire-gallery-service", || {
            if !file::exists(ctx, RETIRED_UNIT_PATH) {
                return Ok(Outcome::Skipped);
            }

            systemd::disable(ctx, RETIRED_UNIT)?;
            file::remove(ctx, RETIRED_UNIT_PATH)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("retire-gallery-address", || {
            if !file::remove(ctx, RETIRED_EXPOSURE)? {
                return Ok(Outcome::Skipped);
            }

            exposure::resync(&|id| ctx.sibling(id))?;

            Ok(Outcome::Done)
        })?;

        ctx.step("retire-shot-command", || {
            if !shot_linked(ctx) {
                return Ok(Outcome::Skipped);
            }

            sys::exec(ctx, Command::new(&["rm", "-f", RETIRED_LINK]))?;

            Ok(Outcome::Done)
        })
    }
}

fn installed_version(ctx: &Context) -> Result<String> {
    let version = headless_installed(ctx);
    if !version.is_empty() {
        return Ok(version);
    }

    let Some(pkg) = installed_package(ctx) else {
        return Ok(String::new());
    };

    Ok(apt::version(ctx, pkg)?)
}

pub(super) fn add_google_repository(ctx: &Context) -> Result<()> {
    if !file::exists(ctx, KEYRING_PATH) {
        apt::dearmor_key(ctx, KEY_URL, KEYRING_PATH)?;
    }

    if !file::same(ctx, SOURCE_PATH, SOURCE_LINE.as_bytes()) {
        file::write_atomic(ctx, SOURCE_PATH, SOURCE_LINE.as_bytes(), 0o644)?;
    }

    Ok(apt::refresh_added(ctx, SOURCE_PATH, &[KEYRING_PATH])?)
}

fn install_playwright_libraries(ctx: &Context) -> Result<()> {
    ctx.step("install-playwright-libraries", || {
        let missing = apt::missing(ctx, &playwright_packages(ctx));
        if missing.is_empty() {
            return Ok(Outcome::Skipped);
        }

        if apt::install(ctx, &missing).is_ok() {
            return Ok(Outcome::Done);
        }

        let refused: Vec<String> = missing.into_iter().filter(|pkg| apt::install(ctx, &[pkg]).is_err()).collect();

        if !refused.is_empty() {
            ctx.warn(&t!("warn.browser.libraries.missing", refused.join(", ")));
        }

        Ok(Outcome::Done)
    })
}

pub(super) fn installed_package(ctx: &Context) -> Option<&'static str> {
    [CHROME_PACKAGE, CHROMIUM_PACKAGE].into_iter().find(|pkg| apt::installed(ctx, pkg))
}

fn gallery_left(ctx: &Context) -> bool {
    file::exists(ctx, RETIRED_UNIT_PATH) || file::exists(ctx, RETIRED_EXPOSURE) || shot_linked(ctx)
}

/// Only a link to the agent is ours to remove; any other program under that name is someone else's.
fn shot_linked(ctx: &Context) -> bool {
    sys::exec(ctx, Command::new(&["readlink", RETIRED_LINK])).is_ok_and(|out| out.stdout.trim() == sudo::BINARY)
}
