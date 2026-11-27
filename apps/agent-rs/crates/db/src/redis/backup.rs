use std::io;
use std::thread;
use std::time::{Duration, Instant};

use i18n::t;
use modules::{Context, Result};
use sys::user::{self, Input};
use sys::{Command, file, systemd};

use super::module::{DROP_IN, UNIT, policy, port, render_config, render_live};
use crate::joined::joined;
use crate::stream::{Reader, TIMEOUT as STREAM_TIMEOUT, Writer};

const SETTLE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const SETTLE_POLL: Duration = Duration::from_secs(1);

const DEFAULT_DIR: &str = "/var/lib/redis";
const DEFAULT_FILENAME: &str = "dump.rdb";
pub(super) const INCOMING_SUFFIX: &str = ".restoring";
const OWNER: &str = "redis";

pub fn snapshot(ctx: &Context, w: Writer) -> Result<()> {
    let (dir, filename) = location(ctx);

    let before = cli(ctx, &["LASTSAVE"])?;
    let reply = cli(ctx, &["BGSAVE", "SCHEDULE"])?;

    // A save within the same second as the last leaves LASTSAVE unchanged, so a finished fork counts as saved too.
    let started = reply.contains("started");
    let saved = || -> Result<bool> {
        if cli(ctx, &["LASTSAVE"])? != before {
            return Ok(true);
        }

        let info = cli(ctx, &["INFO", "persistence"])?;

        Ok(started && field(&info, "rdb_bgsave_in_progress") == "0")
    };

    until(ctx, saved, "backup.redis.snapshot.timeout")?;

    let info = cli(ctx, &["INFO", "persistence"])?;
    if field(&info, "rdb_last_bgsave_status") != "ok" {
        return Err(t!("backup.redis.snapshot.failed", UNIT).into());
    }

    let argv = sys::idle(&["cat", &format!("{}/{filename}", dir.trim_end_matches('/'))]);
    sys::exec(ctx, Command { argv, output: Some(w), timeout: Some(STREAM_TIMEOUT), ..Command::default() })?;

    Ok(())
}

/// An AOF server would start empty on an RDB alone: start without AOF, then turn it on live to rewrite it from the RDB.
pub fn restore_snapshot(ctx: &Context, r: Reader) -> Result<()> {
    let (dir, filename) = location(ctx);

    systemd::stop(ctx, UNIT)?;

    if let Err(error) = swap_in(ctx, &dir, &filename, r) {
        return Err(joined(error, systemd::restart(ctx, UNIT).map_err(Into::into)));
    }

    if !ctx.bool("persistence") {
        return Ok(systemd::restart(ctx, UNIT)?);
    }

    write_drop_in(ctx, false)?;

    let started = systemd::restart(ctx, UNIT).map_err(Into::into).and_then(|()| persist_live(ctx));

    write_drop_in(ctx, true)?;

    started
}

/// Renamed into place only once whole, so a broken stream leaves the server's own files untouched.
fn swap_in(ctx: &Context, dir: &str, filename: &str, r: Reader) -> Result<()> {
    let incoming = format!("{filename}{INCOMING_SUFFIX}");

    let placed = receive(ctx, dir, &incoming, r).and_then(|()| Ok(ctx.sys().rename_in(dir, &incoming, filename)?));
    if let Err(error) = placed {
        let _ = ctx.sys().remove_in(dir, &incoming, false);

        return Err(error);
    }

    for stale in ["appendonlydir", "appendonly.aof"] {
        ctx.sys().remove_in(dir, stale, true)?;
    }

    Ok(())
}

/// Synced and closed before it is renamed in: a write the disk refused is a failed restore.
fn receive(ctx: &Context, dir: &str, name: &str, mut r: Reader) -> Result<()> {
    ctx.log(&format!("snapshot streamed into {}/{name}", dir.trim_end_matches('/')));

    let mut out = ctx.sys().create_in_file(dir, name, OWNER)?;

    let mut received = io::copy(&mut r, &mut out).map(drop);
    if received.is_ok() {
        received = out.sync_all();
    }

    let closed = out.close();

    Ok(received.and(closed)?)
}

fn persist_live(ctx: &Context) -> Result<()> {
    let input = Input {
        env: auth(ctx),
        stdin: render_live(&ctx.secret("password"), true, ctx.int("maxmemory_mb"), &policy(ctx)).into_bytes(),
        ..Input::default()
    };

    user::run_with(ctx, "root", input, &["redis-cli", "-p", &port(ctx).to_string(), "--no-auth-warning"])?;

    let rewritten = || -> Result<bool> {
        let info = cli(ctx, &["INFO", "persistence"])?;

        Ok(field(&info, "aof_enabled") == "1"
            && field(&info, "aof_rewrite_in_progress") == "0"
            && field(&info, "aof_rewrite_scheduled") == "0")
    };

    until(ctx, rewritten, "backup.redis.rewrite.timeout")
}

fn write_drop_in(ctx: &Context, persistent: bool) -> Result<()> {
    let content = render_config(port(ctx), &ctx.secret("password"), persistent, ctx.int("maxmemory_mb"), &policy(ctx));
    file::write_atomic(ctx, DROP_IN, content.as_bytes(), 0o640)?;

    Ok(())
}

fn location(ctx: &Context) -> (String, String) {
    let configured = |key: &str, fallback: &str| {
        cli(ctx, &["CONFIG", "GET", key])
            .ok()
            .map(|out| second(&out))
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| fallback.to_string())
    };

    (configured("dir", DEFAULT_DIR), configured("dbfilename", DEFAULT_FILENAME))
}

/// REDISCLI_AUTH keeps the password out of an argv ps shows.
fn cli(ctx: &Context, words: &[&str]) -> Result<String> {
    let mut argv = vec!["redis-cli".to_string(), "-p".to_string(), port(ctx).to_string(), "--no-auth-warning".to_string()];
    argv.extend(words.iter().map(|word| word.to_string()));

    let out = sys::exec(ctx, Command { argv, env: auth(ctx), ..Command::default() })?;
    let answer = out.stdout.trim().to_string();

    if answer.starts_with("ERR") {
        return Err(answer.into());
    }

    Ok(answer)
}

fn auth(ctx: &Context) -> Vec<String> {
    vec![format!("REDISCLI_AUTH={}", ctx.secret("password"))]
}

fn until(ctx: &Context, mut done: impl FnMut() -> Result<bool>, timeout: &str) -> Result<()> {
    let deadline = Instant::now() + SETTLE_TIMEOUT;

    loop {
        if done()? {
            return Ok(());
        }

        if Instant::now() > deadline {
            return Err(t!(timeout, UNIT).into());
        }

        ctx.log(&format!("{UNIT} still at work, asked again in {}s", SETTLE_POLL.as_secs()));
        thread::sleep(SETTLE_POLL);
    }
}

fn field(info: &str, name: &str) -> String {
    let prefix = format!("{name}:");

    info.split('\n').find_map(|line| line.trim().strip_prefix(&prefix).map(|value| value.trim().to_string())).unwrap_or_default()
}

fn second(out: &str) -> String {
    out.trim().split('\n').nth(1).map(|line| line.trim().to_string()).unwrap_or_default()
}
