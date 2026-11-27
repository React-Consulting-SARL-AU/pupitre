use std::time::Duration;

use contract::ServiceState;
use gocompat::context::Context as Channel;

use crate::{Command, Context, Error, Result, exec};

const UNIT_DIR: &str = "/etc/systemd/system";

const DIAGNOSED_LINES: i64 = 12;
const DIAGNOSE_TIMEOUT: Duration = Duration::from_secs(30);

/// Longer than systemd's own 90 s start limit, so the unit's verdict fails the step, not our clock.
const START_TIMEOUT: Duration = Duration::from_secs(3 * 60);

pub fn enable(ctx: &dyn Context, unit: &str) -> Result<()> {
    exec(ctx, started(&["enable", "--now", unit])).map(|_| ())
}

/// Only for the next boot: a boot oneshot's work has already happened or has nothing to do yet.
pub fn enable_later(ctx: &dyn Context, unit: &str) -> Result<()> {
    exec(ctx, started(&["enable", unit])).map(|_| ())
}

pub fn disable(ctx: &dyn Context, unit: &str) -> Result<()> {
    exec(ctx, started(&["disable", "--now", unit])).map(|_| ())
}

pub fn start(ctx: &dyn Context, unit: &str) -> Result<()> {
    exec(ctx, started(&["start", unit])).map(|_| ())
}

pub fn stop(ctx: &dyn Context, unit: &str) -> Result<()> {
    exec(ctx, started(&["stop", unit])).map(|_| ())
}

pub fn restart(ctx: &dyn Context, unit: &str) -> Result<()> {
    exec(ctx, started(&["restart", unit])).map(|_| ())
}

pub fn reload(ctx: &dyn Context, unit: &str) -> Result<()> {
    exec(ctx, started(&["reload", unit])).map(|_| ())
}

/// systemctl only says the job failed; the reason is in the unit's own journal.
pub fn diagnose(ctx: &dyn Context, unit: &str) -> String {
    recent(ctx, unit, DIAGNOSED_LINES)
}

/// Current run only, so a daemon restarted on new credentials is not judged on what it said of the old ones.
pub fn recent(ctx: &dyn Context, unit: &str, lines: i64) -> String {
    let id = invocation(ctx, unit);
    let scope = if id.is_empty() { vec!["-u".to_string(), unit.to_string()] } else { vec![format!("_SYSTEMD_INVOCATION_ID={id}")] };

    let mut argv: Vec<String> =
        ["journalctl", "-n", &lines.to_string(), "--no-pager", "-o", "cat"].iter().map(|word| word.to_string()).collect();
    argv.extend(scope);

    let Ok(out) = ctx.sys().run(Command { timeout: Some(DIAGNOSE_TIMEOUT), ..Command::new(&argv) }) else {
        return String::new();
    };

    let kept: Vec<&str> = out.stdout.trim().split('\n').map(str::trim).filter(|line| !line.is_empty()).collect();

    kept.join(" / ")
}

/// Every run included, unlike recent.
pub fn journal(ctx: &dyn Context, unit: &str, lines: i64) -> Result<Vec<String>> {
    let out = ctx.sys().run(Command { timeout: Some(DIAGNOSE_TIMEOUT), ..Command::new(&journalctl(unit, lines)) })?;

    Ok(out.stdout.trim_end_matches('\n').split('\n').filter(|line| !line.is_empty()).map(str::to_string).collect())
}

pub fn follow(ctx: &dyn Context, channel: &Channel, unit: &str, lines: i64, limit: Duration, emit: &mut dyn FnMut(&str)) -> Result<()> {
    let mut argv = journalctl(unit, lines);
    argv.push("-f".to_string());

    ctx.sys().stream(Command { timeout: Some(limit), context: Some(channel.clone()), ..Command::new(&argv) }, emit)
}

fn journalctl(unit: &str, lines: i64) -> Vec<String> {
    ["journalctl", "-u", unit, "-n", &lines.to_string(), "--no-pager", "-o", "cat"].iter().map(|word| word.to_string()).collect()
}

fn invocation(ctx: &dyn Context, unit: &str) -> String {
    match ctx.sys().run(systemctl(&["show", "-p", "InvocationID", "--value", unit])) {
        Ok(out) => out.stdout.trim().to_string(),
        Err(_) => String::new(),
    }
}

pub fn loaded(ctx: &dyn Context, unit: &str) -> bool {
    matches!(ctx.sys().run(systemctl(&["show", "-p", "LoadState", "--value", unit])), Ok(out) if out.stdout.trim() == "loaded")
}

pub fn active(ctx: &dyn Context, unit: &str) -> bool {
    matches!(ctx.sys().run(systemctl(&["is-active", unit])), Ok(out) if out.stdout.trim() == "active")
}

/// is-active exits non-zero for every state but active, and still prints that state.
pub fn state(ctx: &dyn Context, unit: &str) -> ServiceState {
    let printed = match ctx.sys().run(systemctl(&["is-active", unit])) {
        Ok(out) | Err(Error::Exit { output: out, .. }) => out.stdout,
        Err(_) => String::new(),
    };

    match printed.trim() {
        "active" | "activating" | "reloading" => ServiceState::Running,
        "inactive" | "deactivating" => ServiceState::Stopped,
        "failed" => ServiceState::Failed,
        _ => ServiceState::Unknown,
    }
}

pub fn write_unit(ctx: &dyn Context, name: &str, content: &[u8]) -> Result<()> {
    let path = format!("{UNIT_DIR}/{name}.service");

    ctx.log(&format!("write {path}"));

    ctx.sys().write_file(&path, content, 0o644)?;

    exec(ctx, systemctl(&["daemon-reload"])).map(|_| ())
}

fn systemctl(args: &[&str]) -> Command {
    let argv: Vec<&str> = std::iter::once("systemctl").chain(args.iter().copied()).collect();

    Command::new(&argv)
}

fn started(args: &[&str]) -> Command {
    Command { timeout: Some(START_TIMEOUT), ..systemctl(args) }
}

#[cfg(test)]
mod tests;
