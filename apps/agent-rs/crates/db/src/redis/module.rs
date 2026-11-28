use contract::{FieldProblem, Manifest};
use i18n::t;
use modules::{Context, Outcome, Preflighter, Result, Status, port_taken, problems};
use sys::user::{self, Input};
use sys::{apt, env, file, systemd};

use super::manifest::manifest;

pub const DEFAULT_PORT: i64 = 6379;

/// Without a maxmemory cap Redis evicts nothing, whatever the policy says.
pub const DEFAULT_POLICY: &str = "allkeys-lru";
const NO_EVICTION: &str = "noeviction";

pub(super) const PKG: &str = "redis-server";
pub(super) const UNIT: &str = "redis-server";
pub(super) const CONF_PATH: &str = "/etc/redis/redis.conf";
pub(super) const DROP_IN: &str = "/etc/redis/pupitre.conf";

pub(super) const PASSWORD_KEY: &str = "REDIS_PASSWORD";

pub(super) const POLICIES: [&str; 7] =
    [DEFAULT_POLICY, "allkeys-lfu", "allkeys-random", "volatile-lru", "volatile-lfu", "volatile-ttl", NO_EVICTION];

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !apt::installed(ctx, PKG) {
            return Ok(Status::default());
        }

        let version = apt::version(ctx, PKG)?;

        Ok(Status { installed: true, version, configured: file::exists(ctx, DROP_IN), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("install-package", || {
            if apt::installed(ctx, PKG) {
                return Ok(Outcome::Skipped);
            }

            apt::install(ctx, &[PKG])?;

            Ok(Outcome::Done)
        })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let running = running_config(ctx);

        let changed = write_config(ctx)?;
        let included = include_config(ctx)?;

        store_password(ctx)?;

        let applied = apply_live(ctx, &running, changed && !included)?;

        restart(ctx, (changed || included) && !applied)?;

        verify(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-package", || {
            if !apt::upgrade(ctx, PKG)? {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        self.configure(ctx)
    }

    /// What Redis wrote under /var/lib/redis belongs to the client, and stays there.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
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

        ctx.step("remove-config", || {
            if !file::remove(ctx, DROP_IN)? {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        ctx.step("forget-password", || {
            if !env::unset(ctx, PASSWORD_KEY)? {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let status = self.check(ctx)?;

        Ok(Status {
            state: systemd::state(ctx, UNIT),
            port: port(ctx),
            unit: UNIT.to_string(),
            credentials: [(t!("module.db.redis.password.label"), PASSWORD_KEY.to_string())].into(),
            ..status
        })
    }
}

impl Preflighter for Module {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem> {
        problems([port_taken(ctx, "port")])
    }
}

#[derive(Default)]
struct Live {
    port: i64,
    password: String,
    known: bool,
}

fn running_config(ctx: &Context) -> Live {
    let Ok(previous) = file::read(ctx, DROP_IN) else {
        return Live::default();
    };

    if !systemd::active(ctx, UNIT) {
        return Live::default();
    }

    let Ok(Some(password)) = env::get(ctx, PASSWORD_KEY) else {
        return Live::default();
    };

    Live { port: port_of(&String::from_utf8_lossy(&previous)), password, known: true }
}

fn port_of(config: &str) -> i64 {
    config.split('\n').filter_map(|line| line.strip_prefix("port ")).find_map(|value| value.trim().parse().ok()).unwrap_or(0)
}

/// CONFIG SET spares a restart that would empty a cache without persistence; stdin and REDISCLI_AUTH keep secrets out of ps.
fn apply_live(ctx: &Context, running: &Live, wanted: bool) -> Result<bool> {
    let mut applied = false;

    ctx.step("apply-config", || {
        if !wanted || !running.known || running.port != port(ctx) {
            return Ok(Outcome::Skipped);
        }

        let input = Input {
            env: vec![format!("REDISCLI_AUTH={}", running.password)],
            stdin: render_live(&ctx.secret("password"), ctx.bool("persistence"), ctx.int("maxmemory_mb"), &policy(ctx)).into_bytes(),
            ..Input::default()
        };

        let answer = user::run_with(ctx, "root", input, &["redis-cli", "-p", &running.port.to_string(), "--no-auth-warning"]);
        if answer.as_ref().map_or(true, |out| out.contains("ERR")) {
            ctx.log(&format!("{UNIT} did not take the new settings live, restarting it instead"));

            return Ok(Outcome::Skipped);
        }

        applied = true;

        Ok(Outcome::Done)
    })?;

    Ok(applied)
}

fn write_config(ctx: &Context) -> Result<bool> {
    let content = render_config(port(ctx), &ctx.secret("password"), ctx.bool("persistence"), ctx.int("maxmemory_mb"), &policy(ctx));
    let mut changed = false;

    ctx.step("write-config", || {
        if file::same(ctx, DROP_IN, content.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        file::write_atomic(ctx, DROP_IN, content.as_bytes(), 0o640)?;

        changed = true;
        file::chown(ctx, DROP_IN, "root", "redis")?;

        Ok(Outcome::Done)
    })?;

    Ok(changed)
}

fn include_config(ctx: &Context) -> Result<bool> {
    let mut changed = false;

    ctx.step("include-config", || {
        if !file::ensure_line(ctx, CONF_PATH, &format!("include {DROP_IN}"))? {
            return Ok(Outcome::Skipped);
        }

        changed = true;

        Ok(Outcome::Done)
    })?;

    Ok(changed)
}

fn store_password(ctx: &Context) -> Result<()> {
    ctx.step("store-password", || {
        if !env::set(ctx, PASSWORD_KEY, &ctx.secret("password"))? {
            return Ok(Outcome::Skipped);
        }

        Ok(Outcome::Done)
    })
}

fn restart(ctx: &Context, changed: bool) -> Result<()> {
    ctx.step("enable-service", || {
        if systemd::active(ctx, UNIT) && !changed {
            return Ok(Outcome::Skipped);
        }

        systemd::enable(ctx, UNIT)?;
        systemd::restart(ctx, UNIT)?;

        Ok(Outcome::Done)
    })
}

/// REDISCLI_AUTH keeps the password out of an argv ps shows.
fn verify(ctx: &Context) -> Result<()> {
    ctx.step("verify-auth", || {
        let input = Input { env: vec![format!("REDISCLI_AUTH={}", ctx.secret("password"))], ..Input::default() };

        let answer = user::run_with(ctx, "root", input, &["redis-cli", "-p", &port(ctx).to_string(), "--no-auth-warning", "ping"]);
        if answer.map_or(true, |out| out.trim() != "PONG") {
            return Err(t!("module.db.redis.auth.refused", UNIT).into());
        }

        Ok(Outcome::Skipped)
    })
}

pub(super) fn port(ctx: &Context) -> i64 {
    match ctx.int("port") {
        0 => DEFAULT_PORT,
        chosen => chosen,
    }
}

pub(super) fn policy(ctx: &Context) -> String {
    let chosen = ctx.string("maxmemory_policy").trim().to_string();
    if !POLICIES.contains(&chosen.as_str()) {
        return DEFAULT_POLICY.to_string();
    }

    chosen
}

pub(super) fn render_live(password: &str, persistence: bool, maxmemory_mb: i64, policy: &str) -> String {
    let mut lines = vec![format!("CONFIG SET requirepass {}", quote(password))];

    if persistence {
        lines.extend(["CONFIG SET appendonly yes".to_string(), "CONFIG SET appendfsync everysec".to_string()]);
    } else {
        lines.extend(["CONFIG SET appendonly no".to_string(), r#"CONFIG SET save """#.to_string()]);
    }

    if maxmemory_mb > 0 {
        lines.extend([format!("CONFIG SET maxmemory {maxmemory_mb}mb"), format!("CONFIG SET maxmemory-policy {policy}")]);
    } else {
        lines.extend(["CONFIG SET maxmemory 0".to_string(), format!("CONFIG SET maxmemory-policy {NO_EVICTION}")]);
    }

    format!("{}\n", lines.join("\n"))
}

/// A bare value stops at a space or a #; redis.conf and redis-cli both read this escaped, double-quoted form.
fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

pub(super) fn render_config(port: i64, password: &str, persistence: bool, maxmemory_mb: i64, policy: &str) -> String {
    let mut out = format!("bind 127.0.0.1 ::1\nport {port}\nprotected-mode yes\nrequirepass {}\n", quote(password));

    if persistence {
        out.push_str("appendonly yes\nappendfsync everysec\n");
    } else {
        out.push_str("appendonly no\nsave \"\"\n");
    }

    if maxmemory_mb > 0 {
        out.push_str(&format!("maxmemory {maxmemory_mb}mb\nmaxmemory-policy {policy}\n"));
    } else {
        out.push_str(&format!("maxmemory-policy {NO_EVICTION}\n"));
    }

    out
}
