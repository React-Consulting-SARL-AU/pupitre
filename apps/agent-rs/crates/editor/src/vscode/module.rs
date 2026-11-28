use std::collections::BTreeSet;
use std::sync::LazyLock;

use contract::{Login, Manifest, ServiceState};
use i18n::t;
use modules::{Account, Context, Outcome, Result, Status, download};
use regex::Regex;
use runtime::{home_path, shell};
use sys::{file, systemd, user};

use super::manifest::{ID, manifest};
use super::release::{Release, cli, extensions, pinned, recorded, resolve};

pub const UNIT: &str = "pupitre-code-tunnel";

pub const SERVER_ROOT: &str = home_path!("/.vscode-server");
pub(super) const BIN_ROOT: &str = home_path!("/.vscode-server/bin");
pub(super) const CLI_SERVERS: &str = home_path!("/.vscode-server/cli/servers");
pub(super) const POINTER_PATH: &str = home_path!("/.vscode-server/pupitre-release.json");

pub(super) const CLI_PATH: &str = "/usr/local/bin/code";
const CLI_DIR: &str = "/usr/local/bin";
pub(super) const CLI_ARCHIVE: &str = "code-cli.tar.gz";
pub(super) const SERVER_ARCHIVE: &str = "code-server.tar.gz";
pub(super) const UNIT_PATH: &str = "/etc/systemd/system/pupitre-code-tunnel.service";

pub(super) const HOSTNAME_PATH: &str = "/etc/hostname";
const DEFAULT_NAME: &str = "pupitre";
/// code tunnel --name takes letters, digits and hyphens, this many at most.
const TUNNEL_NAME_LENGTH: usize = 20;

static NOT_IN_TUNNEL_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new("[^a-z0-9-]+").expect("valid pattern"));

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        let installed = recorded(ctx);
        if installed.commit.is_empty() || !file::exists(ctx, &installed.server_dir()) {
            return Ok(Status::default());
        }

        Ok(Status { installed: true, configured: file::exists(ctx, CLI_PATH), version: installed.version, ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        install_cli(ctx)?;
        install_server(ctx, pinned)?;

        Ok(())
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let found = pinned(ctx)?;

        configure(ctx, &found)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        // Unpacked over the command in place: a machine that loses its network keeps the CLI it had.
        ctx.step("upgrade-cli", || {
            if !file::exists(ctx, CLI_PATH) {
                return Ok(Outcome::Skipped);
            }

            let found = cli(ctx)?;
            if download::recorded(ctx, &cli_id()) == found.commit {
                return Ok(Outcome::Skipped);
            }

            fetch_cli(ctx, &found)?;

            Ok(Outcome::Done)
        })?;

        install_cli(ctx)?;

        let previous = recorded(ctx);
        let found = install_server(ctx, resolve)?;

        remove_server(ctx, "remove-previous-server", &previous, &found.commit)?;

        configure(ctx, &found)
    }

    /// Extensions and the client's files stay; only the server, the CLI and the tunnel go.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        tunnel(ctx, false)?;
        remove_server(ctx, "remove-server", &recorded(ctx), "")?;

        ctx.step("remove-cli", || {
            let removed = file::remove(ctx, CLI_PATH)?;
            let forgotten = download::forget(ctx, &cli_id())?;

            Ok(if removed || forgotten { Outcome::Done } else { Outcome::Skipped })
        })?;

        ctx.step("forget-release", || {
            let removed = file::remove(ctx, POINTER_PATH)?;

            Ok(if removed { Outcome::Done } else { Outcome::Skipped })
        })
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Unknown };

        if file::exists(ctx, UNIT_PATH) {
            status.state = systemd::state(ctx, UNIT);
            status.unit = UNIT.into();
        }

        Ok(status)
    }
}

impl Account for Module {
    /// code tunnel user show names the provider, never the account, and exits 1 when nobody signed in.
    fn login(&self, ctx: &Context) -> Option<Login> {
        if !file::exists(ctx, UNIT_PATH) {
            return None;
        }

        let (out, failed) = match login::ask(ctx, &[], &[CLI_PATH, "tunnel", "user", "show"]) {
            Ok(out) => (out, false),
            Err(err) => (err.output().cloned().unwrap_or_default(), true),
        };
        let answer = format!("{}\n{}", out.stdout, out.stderr);
        let answer = answer.trim();

        if answer.contains("not logged in") {
            return login::signed_out(&t!("login.vscode.fix"));
        }

        if !failed && answer.starts_with("logged in") {
            return login::signed_in(answer.strip_prefix("logged in with provider").unwrap_or(answer).trim());
        }

        login::unknown(&t!("login.unanswered", "VS Code", "code tunnel user show"))
    }
}

fn install_cli(ctx: &Context) -> Result<()> {
    ctx.step("install-cli", || {
        if file::exists(ctx, CLI_PATH) {
            return Ok(Outcome::Skipped);
        }

        let found = cli(ctx)?;
        fetch_cli(ctx, &found)?;

        Ok(Outcome::Done)
    })
}

fn fetch_cli(ctx: &Context, found: &Release) -> Result<()> {
    let staged = download::verified(ctx, CLI_ARCHIVE, &found.url, &found.sha256)?;

    download::extract(ctx, &staged.path, CLI_DIR, 0, "root")?;
    user::run(ctx, "root", &["chmod", "0755", CLI_PATH])?;

    if !file::exists(ctx, CLI_PATH) {
        return Err(t!("modules.vscode.cli_missing", CLI_PATH).into());
    }

    download::record(ctx, &cli_id(), &found.commit)
}

fn cli_id() -> String {
    format!("{ID}.cli")
}

fn install_server(ctx: &Context, choose: fn(&Context) -> Result<Release>) -> Result<Release> {
    let mut found = Release::default();

    ctx.step("install-server", || {
        found = choose(ctx)?;

        if file::exists(ctx, &found.server_cli()) {
            return Ok(Outcome::Skipped);
        }

        unpack_server(ctx, &found)?;

        Ok(Outcome::Done)
    })?;

    link_server(ctx, &found)?;

    Ok(found)
}

fn unpack_server(ctx: &Context, found: &Release) -> Result<()> {
    for dir in [SERVER_ROOT.to_string(), BIN_ROOT.to_string(), found.server_dir()] {
        ctx.sys().mkdir_all(&dir, 0o755)?;
        file::chown(ctx, &dir, shell::USER, shell::USER)?;
    }

    let staged = download::verified(ctx, SERVER_ARCHIVE, &found.url, &found.sha256)?;

    download::extract(ctx, &staged.path, &found.server_dir(), 1, shell::USER)?;

    if !file::exists(ctx, &found.server_cli()) {
        return Err(t!("modules.vscode.server_missing", found.server_dir()).into());
    }

    Ok(())
}

fn link_server(ctx: &Context, found: &Release) -> Result<()> {
    ctx.step("link-server", || {
        let link = found.server_link();
        if target(ctx, &link) == found.server_dir() {
            return Ok(Outcome::Skipped);
        }

        for dir in [CLI_SERVERS.to_string(), format!("{CLI_SERVERS}/Stable-{}", found.commit)] {
            ctx.sys().mkdir_all(&dir, 0o755)?;
            file::chown(ctx, &dir, shell::USER, shell::USER)?;
        }

        user::run(ctx, shell::USER, &["ln", "-sfn", &found.server_dir(), &link])?;

        Ok(Outcome::Done)
    })
}

fn configure(ctx: &Context, found: &Release) -> Result<()> {
    record_release(ctx, found)?;
    install_extensions(ctx)?;

    tunnel(ctx, ctx.bool("tunnel"))
}

fn record_release(ctx: &Context, found: &Release) -> Result<()> {
    ctx.step("record-release", || {
        let content = found.record();
        if file::same(ctx, POINTER_PATH, &content) {
            return Ok(Outcome::Skipped);
        }

        file::write_atomic(ctx, POINTER_PATH, &content, 0o644)?;
        file::chown(ctx, POINTER_PATH, shell::USER, shell::USER)?;

        Ok(Outcome::Done)
    })
}

fn install_extensions(ctx: &Context) -> Result<()> {
    ctx.step("install-extensions", || {
        let wanted = extensions(ctx);
        if wanted.is_empty() {
            return Ok(Outcome::Skipped);
        }

        let installed = recorded(ctx);
        if installed.commit.is_empty() {
            return Err(t!("modules.vscode.no_server").into());
        }

        let missing = absent(ctx, &installed, wanted);
        if missing.is_empty() {
            return Ok(Outcome::Skipped);
        }

        for extension in &missing {
            if user::run(ctx, shell::USER, &[installed.server_cli().as_str(), "--install-extension", extension, "--force"]).is_err() {
                ctx.warn(&t!("warn.vscode.extension.refused", extension.as_str()));
            }
        }

        Ok(Outcome::Done)
    })
}

fn absent(ctx: &Context, installed: &Release, wanted: Vec<String>) -> Vec<String> {
    let Ok(out) = user::run(ctx, shell::USER, &[installed.server_cli().as_str(), "--list-extensions"]) else {
        return wanted;
    };

    let present: BTreeSet<String> = out.split('\n').map(|line| line.trim().to_lowercase()).collect();

    wanted.into_iter().filter(|extension| !present.contains(&extension.to_lowercase())).collect()
}

/// Without the tunnel VS Code goes through the app's SSH session, so the service exists only when asked for.
fn tunnel(ctx: &Context, wanted: bool) -> Result<()> {
    if !wanted {
        return ctx.step("disable-tunnel", || {
            if !file::exists(ctx, UNIT_PATH) {
                return Ok(Outcome::Skipped);
            }

            systemd::disable(ctx, UNIT)?;

            let removed = file::remove(ctx, UNIT_PATH)?;

            Ok(if removed { Outcome::Done } else { Outcome::Skipped })
        });
    }

    let content = unit(&tunnel_name(&machine_name(ctx)));
    let mut changed = false;

    ctx.step("write-tunnel-service", || {
        if file::same(ctx, UNIT_PATH, content.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        changed = true;
        ctx.warn(&t!("warn.vscode.tunnel.login", CLI_PATH));

        systemd::write_unit(ctx, UNIT, content.as_bytes())?;

        Ok(Outcome::Done)
    })?;

    ctx.step("enable-tunnel-service", || {
        if systemd::active(ctx, UNIT) && !changed {
            return Ok(Outcome::Skipped);
        }

        systemd::enable(ctx, UNIT)?;
        systemd::restart(ctx, UNIT)?;

        Ok(Outcome::Done)
    })
}

fn unit(name: &str) -> String {
    format!(
        "[Unit]\nDescription=Tunnel VS Code Pupitre\nAfter=network-online.target\n\n[Service]\nType=simple\nUser={}\nExecStart={CLI_PATH} tunnel --accept-server-license-terms --name {name}\nRestart=always\nRestartSec=5\n\n[Install]\nWantedBy=multi-user.target\n",
        shell::USER
    )
}

fn remove_server(ctx: &Context, step: &str, installed: &Release, keep: &str) -> Result<()> {
    ctx.step(step, || {
        if installed.commit.is_empty() || installed.commit == keep || !file::exists(ctx, &installed.server_dir()) {
            return Ok(Outcome::Skipped);
        }

        user::run(ctx, shell::USER, &["rm", "-rf", &installed.server_dir(), &installed.server_link()])?;

        Ok(Outcome::Done)
    })
}

fn target(ctx: &Context, link: &str) -> String {
    user::run(ctx, shell::USER, &["readlink", link]).map(|out| out.trim().to_string()).unwrap_or_default()
}

fn machine_name(ctx: &Context) -> String {
    file::read(ctx, HOSTNAME_PATH).map(|raw| String::from_utf8_lossy(&raw).trim().to_string()).unwrap_or_default()
}

pub(super) fn tunnel_name(hostname: &str) -> String {
    let mut name = NOT_IN_TUNNEL_NAME.replace_all(&hostname.to_lowercase(), "-").into_owned();
    name.truncate(TUNNEL_NAME_LENGTH);

    match name.trim_matches('-') {
        "" => DEFAULT_NAME.into(),
        trimmed => trimmed.into(),
    }
}
