use std::collections::BTreeSet;

use contract::Manifest;
use i18n::t;
use modules::{Context, Outcome, Result, Status};
use sys::{Command, apt, exec, file, systemd, ufw};

use super::harden::{effective_config, harden, message, reload_sshd};
use super::links::{protect_links, remove_links_sysctl};
use super::manifest::manifest;

pub const USER: &str = "dev";
pub const FRAGMENT_PATH: &str = "/etc/ssh/sshd_config.d/10-pupitre.conf";
pub const PREPARED_PATH: &str = "/etc/pupitre/sshd.conf";
pub const PACKAGES: [&str; 3] = ["ufw", "fail2ban", "python3-systemd"];

const PREPARED_DIR: &str = "/etc/pupitre";
pub(super) const JAIL_PATH: &str = "/etc/fail2ban/jail.d/pupitre.local";
pub(super) const JAIL_UNIT: &str = "fail2ban";
const SSH_SOCKET: &str = "ssh.socket";
const SSH_PORT: u16 = 22;
const ALT_PORT: u16 = 443;
const COMMENT: &str = "ssh";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub ssh_443: bool,
    pub keep_root: bool,
}

pub(super) fn options(ctx: &Context) -> Options {
    Options { ssh_443: ctx.bool("ssh_443"), keep_root: ctx.bool("keep_root") }
}

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !apt::missing(ctx, &PACKAGES).is_empty() {
            return Ok(Status::default());
        }

        let version = apt::version(ctx, "fail2ban")?;

        Ok(Status { installed: true, version, configured: file::exists(ctx, PREPARED_PATH), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("install-packages", || {
            let missing = apt::missing(ctx, &PACKAGES);
            if missing.is_empty() {
                return Ok(Outcome::Skipped);
            }

            apt::install(ctx, &missing)?;

            Ok(Outcome::Done)
        })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let mut jail_changed = false;

        let ports = configure_firewall(ctx)?;

        ctx.step("write-fail2ban-jail", || {
            let content = jail(&ports);
            if file::same(ctx, JAIL_PATH, content.as_bytes()) {
                return Ok(Outcome::Skipped);
            }

            jail_changed = true;

            file::write_atomic(ctx, JAIL_PATH, content.as_bytes(), 0o644)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("enable-fail2ban", || {
            if !systemd::active(ctx, JAIL_UNIT) {
                systemd::enable(ctx, JAIL_UNIT)?;

                return Ok(Outcome::Done);
            }

            if !jail_changed {
                return Ok(Outcome::Skipped);
            }

            systemd::reload(ctx, JAIL_UNIT)?;

            Ok(Outcome::Done)
        })?;

        protect_links(ctx)?;

        ctx.step("prepare-sshd-fragment", || {
            let content = fragment(options(ctx));
            if file::same(ctx, PREPARED_PATH, content.as_bytes()) {
                return Ok(Outcome::Skipped);
            }

            ctx.sys().mkdir_all(PREPARED_DIR, 0o700)?;
            file::write_atomic(ctx, PREPARED_PATH, content.as_bytes(), 0o600)?;

            Ok(Outcome::Done)
        })?;

        apply_fragment(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-packages", || {
            let mut outcome = Outcome::Skipped;

            for pkg in PACKAGES {
                if apt::upgrade(ctx, pkg)? {
                    outcome = Outcome::Done;
                }
            }

            Ok(outcome)
        })?;

        self.configure(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        ctx.step("reopen-sshd", || {
            let previous = match file::read(ctx, FRAGMENT_PATH) {
                Ok(previous) => previous,
                Err(err) if err.is_not_exist() => return Ok(Outcome::Skipped),
                Err(err) => return Err(err.into()),
            };

            file::remove(ctx, FRAGMENT_PATH)?;

            let reopened = exec(ctx, Command::new(&["sshd", "-t"])).map(drop).and_then(|()| reload_sshd(ctx));
            if let Err(err) = reopened {
                return Err(joined(err, file::write_atomic(ctx, FRAGMENT_PATH, &previous, 0o644)));
            }

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-prepared-fragment", || Ok(super::links::done_if(file::remove(ctx, PREPARED_PATH)?)))?;

        ctx.step("remove-fail2ban-jail", || {
            if !file::remove(ctx, JAIL_PATH)? {
                return Ok(Outcome::Skipped);
            }

            if systemd::active(ctx, JAIL_UNIT) {
                systemd::reload(ctx, JAIL_UNIT)?;
            }

            Ok(Outcome::Done)
        })?;

        remove_links_sysctl(ctx)?;

        ctx.step("disable-firewall", || {
            if !firewall_status(ctx).active {
                return Ok(Outcome::Skipped);
            }

            ufw::run(ctx, &["--force", "disable"])?;

            Ok(Outcome::Done)
        })
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = systemd::state(ctx, JAIL_UNIT);
        status.unit = JAIL_UNIT.into();
        status.port = SSH_PORT.into();

        Ok(status)
    }
}

/// errors.Join: each message on its own line, a nil one dropped.
fn joined(first: sys::Error, second: sys::Result<()>) -> modules::Error {
    match second {
        Ok(()) => first.into(),
        Err(second) => format!("{first}\n{second}").into(),
    }
}

/// Only on a hardened machine, and never closes root: only harden checks dev's key works before shutting it.
fn apply_fragment(ctx: &Context) -> Result<()> {
    if !file::exists(ctx, FRAGMENT_PATH) || file::same(ctx, FRAGMENT_PATH, fragment(options(ctx)).as_bytes()) {
        return Ok(());
    }

    if !options(ctx).keep_root && root_open_in(ctx) {
        return ctx.step("keep-sshd-fragment", || {
            ctx.warn(&t!("warn.hardening.root_stays_open"));

            Ok(Outcome::Skipped)
        });
    }

    let result = harden(ctx);
    if !result.reason.is_empty() {
        return Err(result.reason.into());
    }

    Ok(())
}

fn root_open_in(ctx: &Context) -> bool {
    let Ok(live) = file::read(ctx, FRAGMENT_PATH) else {
        return true;
    };

    for line in String::from_utf8_lossy(&live).split('\n') {
        if let Some((directive, value)) = line.trim().split_once(' ')
            && directive.eq_ignore_ascii_case("PermitRootLogin")
        {
            return value.trim() != "no";
        }
    }

    true
}

pub fn fragment(options: Options) -> String {
    let (root_login, allowed) = if options.keep_root { ("prohibit-password", format!("{USER} root")) } else { ("no", USER.to_string()) };

    let mut content = format!(
        "PermitRootLogin {root_login}\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nPubkeyAuthentication yes\nAllowUsers {allowed}\nClientAliveInterval 30\nClientAliveCountMax 6\n"
    );
    if options.ssh_443 {
        content.push_str("Port 22\nPort 443\n");
    }

    content
}

/// rsyslog is absent on Ubuntu 24.04, so the sshd jail must read the journal rather than /var/log/auth.log.
pub(super) fn jail(ports: &[u16]) -> String {
    let listed: Vec<String> = ports.iter().map(u16::to_string).collect();

    format!("[sshd]\nenabled = true\nbackend = systemd\nport = {}\nmaxretry = 5\nfindtime = 10m\nbantime = 1h\n", listed.join(","))
}

fn rule(port: u16) -> String {
    format!("{port}/tcp")
}

/// Ports are allowed before the default turns to deny and ufw comes up last, so sshd is never cut off.
fn configure_firewall(ctx: &Context) -> Result<Vec<u16>> {
    let mut wanted = Vec::new();

    ctx.step("configure-firewall", || {
        wanted = wanted_ports(ctx).map_err(|err| t!("harden.ports.unreadable", message(&err)))?;

        let status = firewall_status(ctx);
        if status.matches(&wanted) {
            return Ok(Outcome::Skipped);
        }

        let mut commands: Vec<Vec<String>> =
            wanted.iter().map(|port| vec!["allow".into(), rule(*port), "comment".into(), COMMENT.into()]).collect();

        commands.push(vec!["--force".into(), "default".into(), "deny".into(), "incoming".into()]);
        commands.push(vec!["--force".into(), "default".into(), "allow".into(), "outgoing".into()]);

        if status.stale(&wanted) {
            commands.push(vec!["delete".into(), "allow".into(), rule(ALT_PORT)]);
        }

        if !status.active {
            commands.push(vec!["--force".into(), "enable".into()]);
        }

        for argv in commands {
            ufw::run(ctx, &argv)?;
        }

        Ok(Outcome::Done)
    })?;

    Ok(wanted)
}

/// 443 that only the live fragment gave sshd goes with that fragment later in this same configure.
fn wanted_ports(ctx: &Context) -> Result<Vec<u16>> {
    let mut listened = listened_ports(ctx)?;

    let ssh_443 = ctx.bool("ssh_443");
    if !ssh_443 && live_fragment_opens(ctx, ALT_PORT) {
        listened.remove(&ALT_PORT);
    }

    if ssh_443 {
        listened.extend([SSH_PORT, ALT_PORT]);
    }

    if listened.is_empty() {
        listened.insert(SSH_PORT);
    }

    Ok(listened.into_iter().collect())
}

/// A ListenAddress may carry its own port, and from Ubuntu 22.10 ssh.socket may listen where sshd_config never said.
fn listened_ports(ctx: &Context) -> Result<BTreeSet<u16>> {
    let out = ctx.sys().run(Command::new(&["sshd", "-T"]))?;
    let effective = effective_config(&out.stdout);

    let mut ports: BTreeSet<u16> = ["port", "listenaddress"]
        .iter()
        .flat_map(|key| effective.get(*key).into_iter().flatten())
        .filter_map(|value| port_of(value))
        .collect();

    if systemd::active(ctx, SSH_SOCKET) {
        let listen = ctx.sys().run(Command::new(&["systemctl", "show", SSH_SOCKET, "--property=Listen", "--value"]))?;

        ports.extend(listen.stdout.split_whitespace().filter_map(port_of));
    }

    let listed: Vec<String> = ports.iter().map(u16::to_string).collect();
    ctx.log(&format!("sshd listens on [{}]", listed.join(" ")));

    Ok(ports)
}

/// strconv.Atoi then 0 < port < 65536: a sign is accepted, as Go's Atoi takes one.
fn port_of(value: &str) -> Option<u16> {
    let value = value.rsplit_once(':').map_or(value, |(_, port)| port);

    let port: i64 = value.parse().ok()?;
    if port > 0 && port < 65536 { u16::try_from(port).ok() } else { None }
}

fn live_fragment_opens(ctx: &Context, port: u16) -> bool {
    let Ok(live) = file::read(ctx, FRAGMENT_PATH) else {
        return false;
    };

    String::from_utf8_lossy(&live).split('\n').any(|line| {
        line.trim()
            .split_once(' ')
            .is_some_and(|(directive, value)| directive.eq_ignore_ascii_case("Port") && value.trim() == port.to_string())
    })
}

#[derive(Default)]
struct Firewall {
    active: bool,
    incoming: String,
    outgoing: String,
    rules: Vec<String>,
    /// Our own rules, read back by their comment: 443 is also Caddy's, and Caddy's rule is Caddy's to close.
    owned: Vec<String>,
}

fn firewall_status(ctx: &Context) -> Firewall {
    let Ok(out) = ctx.sys().run(Command { timeout: Some(ufw::TIMEOUT), ..Command::new(&["ufw", "status", "verbose"]) }) else {
        return Firewall::default();
    };

    let mut status = Firewall::default();

    for line in out.stdout.split('\n') {
        let fields: Vec<&str> = line.split_whitespace().collect();

        if let Some(state) = line.strip_prefix("Status:") {
            status.active = state.trim() == "active";
        } else if line.starts_with("Default:") {
            (status.incoming, status.outgoing) = default_policies(line);
        } else if fields.len() >= 3 && fields[1] == "ALLOW" && fields[2] == "IN" && !line.contains("(v6)") {
            status.rules.push(fields[0].into());
        }
    }

    status.owned = ufw::commented(ctx, COMMENT);

    status
}

fn default_policies(line: &str) -> (String, String) {
    let mut incoming = String::new();
    let mut outgoing = String::new();

    for part in line.strip_prefix("Default:").unwrap_or(line).split(',') {
        let Some((policy, target)) = part.trim().split_once(' ') else {
            continue;
        };

        match target.trim_matches(['(', ')']) {
            "incoming" => incoming = policy.into(),
            "outgoing" => outgoing = policy.into(),
            _ => {}
        }
    }

    (incoming, outgoing)
}

impl Firewall {
    fn allows(&self, port: u16) -> bool {
        self.rules.contains(&rule(port))
    }

    /// Only 443 is ever closed here, and only the rule the hardening added: a port sshd may still listen on stays open.
    fn stale(&self, wanted: &[u16]) -> bool {
        self.owned.contains(&rule(ALT_PORT)) && !wanted.contains(&ALT_PORT)
    }

    fn matches(&self, wanted: &[u16]) -> bool {
        if !self.active || self.incoming != "deny" || self.outgoing != "allow" {
            return false;
        }

        wanted.iter().all(|port| self.allows(*port)) && !self.stale(wanted)
    }
}
