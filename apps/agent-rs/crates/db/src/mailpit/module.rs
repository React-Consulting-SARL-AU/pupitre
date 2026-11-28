use contract::{FieldProblem, Manifest};
use modules::download::{self, GitHubRelease};
use modules::{Context, Outcome, Preflighter, Result, Status, port_taken, problems};
use runtime::{home_path, shell};
use sys::{file, systemd};

use super::manifest::{ID, manifest};

pub const PROGRAM: &str = "mailpit";
pub const UNIT: &str = "pupitre-mailpit";

pub const DEFAULT_SMTP_PORT: i64 = 1025;
pub const DEFAULT_HTTP_PORT: i64 = 8025;

pub const BIN_PATH: &str = "/usr/local/bin/mailpit";
pub(super) const DATA_DIR: &str = home_path!("/.local/share/mailpit");
pub(super) const DATABASE: &str = home_path!("/.local/share/mailpit/mailpit.db");
pub(super) const UNIT_PATH: &str = "/etc/systemd/system/pupitre-mailpit.service";

/// Mailpit ships no checksum file: the download is held to GitHub's own digest of the asset.
pub(super) const RELEASE: GitHubRelease = GitHubRelease { repo: "axllent/mailpit", program: PROGRAM, checksums: "", asset };

fn asset(_: &str) -> String {
    format!("{PROGRAM}-linux-{}.tar.gz", platform())
}

fn platform() -> &'static str {
    if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" }
}

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !file::exists(ctx, BIN_PATH) {
            return Ok(Status::default());
        }

        Ok(Status { installed: true, version: download::recorded(ctx, ID), configured: file::exists(ctx, UNIT_PATH), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        RELEASE.install_step(ctx, ID, BIN_PATH)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        ctx.step("create-data-dir", || {
            if file::exists(ctx, DATA_DIR) {
                return Ok(Outcome::Skipped);
            }

            file::mkdir_owned(ctx, DATA_DIR, shell::USER, shell::USER, 0o750)?;

            Ok(Outcome::Done)
        })?;

        let content = render_unit(smtp_port(ctx), http_port(ctx));
        let mut changed = false;

        ctx.step("write-service", || {
            if file::same(ctx, UNIT_PATH, content.as_bytes()) {
                return Ok(Outcome::Skipped);
            }

            changed = true;
            systemd::write_unit(ctx, UNIT, content.as_bytes())?;

            Ok(Outcome::Done)
        })?;

        ctx.step("enable-service", || {
            if systemd::active(ctx, UNIT) && !changed {
                return Ok(Outcome::Skipped);
            }

            systemd::enable(ctx, UNIT)?;
            systemd::restart(ctx, UNIT)?;

            Ok(Outcome::Done)
        })
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        let before = download::recorded(ctx, ID);

        RELEASE.upgrade_step(ctx, ID, BIN_PATH)?;

        ctx.step("restart-service", || {
            if download::recorded(ctx, ID) == before || !systemd::active(ctx, UNIT) {
                return Ok(Outcome::Skipped);
            }

            systemd::restart(ctx, UNIT)?;

            Ok(Outcome::Done)
        })?;

        self.configure(ctx)
    }

    /// Caught messages stay under the client's home; only the binary and the unit go.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        ctx.step("stop-service", || {
            if !systemd::active(ctx, UNIT) {
                return Ok(Outcome::Skipped);
            }

            systemd::disable(ctx, UNIT)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-service", || {
            if !file::remove(ctx, UNIT_PATH)? {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        RELEASE.remove_step(ctx, ID, BIN_PATH)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let status = self.check(ctx)?;

        Ok(Status { state: systemd::state(ctx, UNIT), port: http_port(ctx), unit: UNIT.to_string(), ..status })
    }
}

impl Preflighter for Module {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem> {
        problems([port_taken(ctx, "smtp_port"), port_taken(ctx, "http_port")])
    }
}

fn smtp_port(ctx: &Context) -> i64 {
    match ctx.int("smtp_port") {
        0 => DEFAULT_SMTP_PORT,
        chosen => chosen,
    }
}

fn http_port(ctx: &Context) -> i64 {
    match ctx.int("http_port") {
        0 => DEFAULT_HTTP_PORT,
        chosen => chosen,
    }
}

fn render_unit(smtp: i64, http: i64) -> String {
    format!(
        "[Unit]
Description=Mailpit
After=network.target

[Service]
Type=simple
User={user}
ExecStart={BIN_PATH} --smtp 127.0.0.1:{smtp} --listen 127.0.0.1:{http} --database {DATABASE}
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
",
        user = shell::USER
    )
}
