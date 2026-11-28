use std::collections::BTreeMap;
use std::time::Duration;

use contract::{Login, Manifest};
use i18n::t;
use modules::{Account, Context, Outcome, Result, Status};
use serde::Deserialize;
use sys::{Command, apt, file, host, systemd, ufw};

use super::manifest::manifest;

pub const PROGRAM: &str = "tailscale";
pub const UNIT: &str = "tailscaled";

pub(super) const PKG: &str = "tailscale";
const KEY_URL: &str = "https://pkgs.tailscale.com/stable/ubuntu/%s.noarmor.gpg";
pub(super) const KEYRING_PATH: &str = "/usr/share/keyrings/tailscale-archive-keyring.gpg";
pub(super) const SOURCE_PATH: &str = "/etc/apt/sources.list.d/tailscale.list";

pub(super) const DEVICE: &str = "tailscale0";
const AUTH_KEY_DIR: &str = "/etc/pupitre";
pub(super) const AUTH_KEY_PATH: &str = "/etc/pupitre/tailscale-auth-key";

/// A refused key answers within seconds; only an unreachable coordination server runs this long.
const JOIN_TIMEOUT: Duration = Duration::from_secs(2 * 60);

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !apt::installed(ctx, PKG) {
            return Ok(Status::default());
        }

        Ok(Status { installed: true, version: apt::version(ctx, PKG)?, configured: status(ctx).running(), ..Status::default() })
    }

    /// Tailscale is not in the Ubuntu archive, hence its own repository.
    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("add-repository", || {
            let release = host::codename(ctx);
            let list = repository(&release);

            if file::exists(ctx, KEYRING_PATH) && file::same(ctx, SOURCE_PATH, &list) {
                return Ok(Outcome::Skipped);
            }

            apt::download_key(ctx, &KEY_URL.replacen("%s", &release, 1), KEYRING_PATH)?;
            file::write_atomic(ctx, SOURCE_PATH, &list, 0o644)?;
            apt::refresh_added(ctx, SOURCE_PATH, &[KEYRING_PATH])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("install-package", || {
            if apt::installed(ctx, PKG) {
                return Ok(Outcome::Skipped);
            }

            apt::install(ctx, &[PKG])?;

            Ok(Outcome::Done)
        })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        ctx.step("enable-service", || {
            if systemd::active(ctx, UNIT) {
                return Ok(Outcome::Skipped);
            }

            systemd::enable(ctx, UNIT)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("join-tailnet", || {
            if status(ctx).running() {
                return Ok(Outcome::Skipped);
            }

            ctx.sys().mkdir_all(AUTH_KEY_DIR, 0o700)?;
            file::write_atomic(ctx, AUTH_KEY_PATH, format!("{}\n", ctx.secret("auth_key")).as_bytes(), 0o600)?;

            let joined = join(ctx);
            let _ = file::remove(ctx, AUTH_KEY_PATH);

            joined
        })?;

        apply_settings(ctx)?;

        ctx.step("open-firewall", || {
            if allowed_on_device(ctx) {
                return Ok(Outcome::Skipped);
            }

            if ufw::run(ctx, &["allow", "in", "on", DEVICE, "comment", "tailscale"]).is_err() {
                ctx.warn(&t!("warn.tailscale.ufw.refused", DEVICE));
            }

            Ok(Outcome::Done)
        })
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-package", || if apt::upgrade(ctx, PKG)? { Ok(Outcome::Done) } else { Ok(Outcome::Skipped) })?;

        self.configure(ctx)
    }

    /// Leave the tailnet before removing the package, or the dead node stays listed in the client's admin console.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        ctx.step("leave-tailnet", || {
            if !apt::installed(ctx, PKG) || !status(ctx).running() {
                return Ok(Outcome::Skipped);
            }

            sys::exec(ctx, Command { timeout: Some(JOIN_TIMEOUT), ..Command::new(&[PROGRAM, "logout"]) })?;

            Ok(Outcome::Done)
        })?;

        ctx.step("close-firewall", || {
            if !allowed_on_device(ctx) {
                return Ok(Outcome::Skipped);
            }

            ufw::run(ctx, &["delete", "allow", "in", "on", DEVICE])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("stop-service", || {
            if !systemd::active(ctx, UNIT) {
                return Ok(Outcome::Skipped);
            }

            systemd::disable(ctx, UNIT)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-package", || {
            if !apt::installed(ctx, PKG) {
                return Ok(Outcome::Skipped);
            }

            apt::remove(ctx, &[PKG])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-repository", || {
            let mut outcome = Outcome::Skipped;

            for path in [SOURCE_PATH, KEYRING_PATH] {
                if file::remove(ctx, path)? {
                    outcome = Outcome::Done;
                }
            }

            Ok(outcome)
        })
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = systemd::state(ctx, UNIT);
        status.unit = UNIT.into();

        Ok(status)
    }
}

/// tailscale status answers locally, without reaching the coordination server.
impl Account for Module {
    fn login(&self, ctx: &Context) -> Option<Login> {
        let parsed = login::ask(ctx, &[], &[PROGRAM, "status", "--json"])
            .ok()
            .and_then(|out| gocompat::json::unmarshal::<Backend>(out.stdout.as_bytes()).ok())
            .filter(|parsed| !parsed.backend_state.is_empty());

        let Some(parsed) = parsed else {
            return login::unknown(&t!("login.unanswered", "Tailscale", format!("{PROGRAM} status")));
        };

        if !parsed.running() {
            return login::signed_out(&t!("login.tailscale.fix"));
        }

        login::signed_in(&parsed.account())
    }
}

/// The key goes through a root-only file, never on an argv ps would show.
fn up_args(ctx: &Context) -> Vec<String> {
    let mut args = vec![PROGRAM.to_string(), "up".into(), format!("--auth-key=file:{AUTH_KEY_PATH}"), "--reset".into()];

    let hostname = wanted_hostname(ctx);
    if !hostname.is_empty() {
        args.push(format!("--hostname={hostname}"));
    }

    if ctx.bool("ssh") {
        args.push("--ssh".into());
    }

    args
}

fn join(ctx: &Context) -> Result<Outcome> {
    sys::exec(ctx, Command { timeout: Some(JOIN_TIMEOUT), ..Command::new(&up_args(ctx)) })?;

    if !status(ctx).running() {
        return Err(t!("modules.tailscale.not_running").into());
    }

    Ok(Outcome::Done)
}

/// A joined node keeps what up gave it, so later changes are set on the running node without a second sign-in.
fn apply_settings(ctx: &Context) -> Result<()> {
    ctx.step("apply-settings", || {
        let wanted = Prefs { hostname: wanted_hostname(ctx), run_ssh: ctx.bool("ssh") };

        if current_prefs(ctx).is_some_and(|current| current == wanted) {
            return Ok(Outcome::Skipped);
        }

        let argv = [PROGRAM.to_string(), "set".into(), format!("--hostname={}", wanted.hostname), format!("--ssh={}", wanted.run_ssh)];
        sys::exec(ctx, Command::new(&argv))?;

        Ok(Outcome::Done)
    })
}

fn wanted_hostname(ctx: &Context) -> String {
    ctx.string("hostname").trim().to_string()
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
struct Prefs {
    #[serde(rename = "Hostname", default)]
    hostname: String,
    #[serde(rename = "RunSSH", default)]
    run_ssh: bool,
}

/// A CLI that cannot answer reads as unknown, so the settings are set again.
fn current_prefs(ctx: &Context) -> Option<Prefs> {
    let out = ctx.sys().run(Command::new(&[PROGRAM, "debug", "prefs"])).ok()?;

    gocompat::json::unmarshal(out.stdout.as_bytes()).ok()
}

#[derive(Debug, Default, Deserialize)]
struct Backend {
    #[serde(rename = "BackendState", default)]
    backend_state: String,
    #[serde(rename = "Self", default)]
    own: Node,
    #[serde(rename = "User", default, deserialize_with = "gocompat::json::nullable")]
    users: BTreeMap<String, User>,
}

#[derive(Debug, Default, Deserialize)]
struct Node {
    #[serde(rename = "DNSName", default)]
    dns_name: String,
}

#[derive(Debug, Default, Deserialize)]
struct User {
    #[serde(rename = "LoginName", default)]
    login_name: String,
}

impl Backend {
    fn running(&self) -> bool {
        self.backend_state == "Running"
    }

    fn account(&self) -> String {
        self.users
            .values()
            .map(|user| user.login_name.clone())
            .find(|name| !name.is_empty())
            .unwrap_or_else(|| self.own.dns_name.strip_suffix('.').unwrap_or(&self.own.dns_name).to_string())
    }
}

fn status(ctx: &Context) -> Backend {
    ctx.sys()
        .run(Command::new(&[PROGRAM, "status", "--json"]))
        .ok()
        .and_then(|out| gocompat::json::unmarshal(out.stdout.as_bytes()).ok())
        .unwrap_or_default()
}

/// Read whether ufw is up or not: the hardening may come after this module.
fn allowed_on_device(ctx: &Context) -> bool {
    ufw::added(ctx).iter().any(|rule| rule.starts_with(&format!("ufw allow in on {DEVICE}")))
}

pub(super) fn repository(release: &str) -> Vec<u8> {
    format!("deb [signed-by={KEYRING_PATH}] https://pkgs.tailscale.com/stable/ubuntu {release} main\n").into_bytes()
}
