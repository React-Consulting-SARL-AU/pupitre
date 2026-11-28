use std::collections::BTreeMap;

use i18n::t;
use modules::{Context, Error, Outcome, Result, StepError};
use serde::Serialize;
use sys::{Command, exec, file, systemd, user};

use super::links::protect_links;
use super::module::{FRAGMENT_PATH, PREPARED_PATH, USER, fragment, options};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct HardenResult {
    pub root_closed: bool,
    pub root_kept: bool,
    pub next_user: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

fn root_stays(reason: String) -> HardenResult {
    HardenResult { next_user: "root".into(), reason, ..HardenResult::default() }
}

fn hardened(keep_root: bool, name: &str) -> HardenResult {
    HardenResult { root_closed: !keep_root, root_kept: keep_root, next_user: name.into(), reason: String::new() }
}

/// Root closes last, only once a key opens dev; any failure after the fragment is written restores the previous one.
pub fn harden(ctx: &Context) -> HardenResult {
    let name = USER;
    let keep_root = options(ctx).keep_root;

    if let Err(err) = protect_links(ctx) {
        return root_stays(message(&err));
    }

    match check_authorized_keys(ctx, name) {
        Err(err) => return root_stays(err.to_string()),
        Ok(Some(reason)) => return root_stays(reason),
        Ok(None) => {}
    }

    let previous = match write_fragment(ctx) {
        Err(err) => return root_stays(err.to_string()),
        Ok(None) => return hardened(keep_root, name),
        Ok(Some(previous)) => previous,
    };

    let validated = ctx.step("validate-sshd-config", || {
        exec(ctx, Command::new(&["sshd", "-t"]))?;

        Ok(Outcome::Done)
    });
    if let Err(err) = validated {
        revert_fragment(ctx, previous.as_deref());

        return root_stays(t!("harden.sshd.invalid", message(&err)));
    }

    let reloaded = ctx.step("reload-sshd", || {
        reload_sshd(ctx)?;

        Ok(Outcome::Done)
    });
    if let Err(err) = reloaded {
        revert_fragment(ctx, previous.as_deref());

        if let Some(again) = restore_sshd(ctx) {
            return root_stays(t!("harden.sshd.reload.unrestored", message(&err), again.to_string()));
        }

        return root_stays(t!("harden.sshd.reload.failed", message(&err)));
    }

    // sshd -t only proves the files parse: an sshd_config without Include would leave root open.
    if let Err(err) = confirm_sshd(ctx, keep_root, name) {
        revert_fragment(ctx, previous.as_deref());

        if let Some(again) = restore_sshd(ctx) {
            return root_stays(t!("harden.sshd.ignored.unrestored", FRAGMENT_PATH, message(&err), again.to_string()));
        }

        return root_stays(t!("harden.sshd.ignored", FRAGMENT_PATH, message(&err)));
    }

    hardened(keep_root, name)
}

/// sshd runs the refused fragment until a second reload: best effort, and its outcome is what the reader is told.
fn restore_sshd(ctx: &Context) -> Option<sys::Error> {
    let mut again = None;

    let _ = ctx.step("restore-sshd", || {
        if let Err(err) = reload_sshd(ctx) {
            ctx.warn(&t!("harden.sshd.unrestored", err.to_string()));
            again = Some(err);
        }

        Ok(Outcome::Done)
    });

    again
}

fn confirm_sshd(ctx: &Context, keep_root: bool, name: &str) -> Result<()> {
    ctx.step("confirm-sshd-config", || {
        let out = exec(ctx, Command::new(&["sshd", "-T", "-C", &format!("user={name}")]))?;
        let effective = effective_config(&out.stdout);

        let root_login = if keep_root { "prohibit-password" } else { "no" };

        let got = root_login_of(effective.get("permitrootlogin").map(Vec::as_slice).unwrap_or_default());
        if got != root_login {
            return Err(format!("permitrootlogin {got}").into());
        }

        let allowed = effective.get("allowusers").cloned().unwrap_or_default();
        if !allowed.iter().any(|user| user == name) {
            return Err(format!("allowusers {}", allowed.join(" ")).into());
        }

        Ok(Outcome::Done)
    })
}

/// sshd -T prints prohibit-password under the name it had before OpenSSH 7.0.
fn root_login_of(values: &[String]) -> String {
    let got = values.join(" ");
    if got == "without-password" {
        return "prohibit-password".into();
    }

    got
}

/// sshd -T prints one keyword per line, lowercased, a list keyword once per value.
pub(super) fn effective_config(dump: &str) -> BTreeMap<String, Vec<String>> {
    let mut effective: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for line in dump.split('\n') {
        if let Some((key, value)) = line.trim().split_once(' ') {
            effective.entry(key.into()).or_default().extend(value.split_whitespace().map(String::from));
        }
    }

    effective
}

/// None when a key opens the user; otherwise the reason root stays open.
fn check_authorized_keys(ctx: &Context, name: &str) -> Result<Option<String>> {
    let path = format!("{}/.ssh/authorized_keys", user::home(name));
    let mut reason = None;

    ctx.step("check-authorized-keys", || {
        if !user::exists(ctx, name) {
            reason = Some(t!("harden.user.missing", name));

            return Ok(Outcome::Done);
        }

        let raw = match file::read(ctx, &path) {
            Ok(raw) => raw,
            Err(err) if err.is_not_exist() => Vec::new(),
            Err(err) => return Err(err.into()),
        };

        if blank(&raw) {
            reason = Some(t!("harden.keys.none", path.as_str()));

            return Ok(Outcome::Done);
        }

        let parsed = keys::parse(&raw);

        for line in &parsed.malformed {
            ctx.log(&format!("{path}: line {line} unreadable, ignored"));
        }

        if parsed.keys.is_empty() {
            reason = Some(t!("harden.keys.malformed", path.as_str(), parsed.malformed.len()));

            return Ok(Outcome::Done);
        }

        let untrusted = untrusted_by_strict_modes(ctx, name);
        if !untrusted.is_empty() {
            reason = Some(t!("harden.keys.untrusted", untrusted, name));

            return Ok(Outcome::Done);
        }

        ctx.log(&format!("{} key(s) open {name}", parsed.keys.len()));

        Ok(Outcome::Done)
    })?;

    Ok(reason)
}

/// StrictModes makes sshd ignore keys another user owns or can write: they would parse here and open nothing.
fn untrusted_by_strict_modes(ctx: &Context, name: &str) -> String {
    let home = user::home(name);

    for rel in [".ssh", ".ssh/authorized_keys"] {
        let path = format!("{home}/{rel}");

        let trusted_owner = file::owner(ctx, &path).is_ok_and(|owner| owner == name || owner == "root");
        if !trusted_owner {
            return path;
        }

        let unwritable = ctx.sys().stat_in(&home, rel).is_ok_and(|node| node.mode & 0o022 == 0);
        if !unwritable {
            return path;
        }
    }

    String::new()
}

/// None when the fragment already held; otherwise what it held before (None inside when there was none).
fn write_fragment(ctx: &Context) -> Result<Option<Option<Vec<u8>>>> {
    let mut previous = None;

    ctx.step("write-sshd-fragment", || {
        let content = prepared_fragment(ctx);
        if file::same(ctx, FRAGMENT_PATH, &content) {
            return Ok(Outcome::Skipped);
        }

        let current = match file::read(ctx, FRAGMENT_PATH) {
            Ok(current) => Some(current),
            Err(err) if err.is_not_exist() => None,
            Err(err) => return Err(err.into()),
        };

        previous = Some(current);

        file::write_atomic(ctx, FRAGMENT_PATH, &content, 0o644)?;

        Ok(Outcome::Done)
    })?;

    Ok(previous)
}

fn prepared_fragment(ctx: &Context) -> Vec<u8> {
    match file::read(ctx, PREPARED_PATH) {
        Ok(content) if !blank(&content) => content,
        _ => fragment(options(ctx)).into_bytes(),
    }
}

/// bytes.TrimSpace: Unicode white space, as Go reads it.
fn blank(raw: &[u8]) -> bool {
    String::from_utf8_lossy(raw).trim().is_empty()
}

fn revert_fragment(ctx: &Context, previous: Option<&[u8]>) {
    let _ = ctx.step("revert-sshd-fragment", || {
        match previous {
            None => {
                file::remove(ctx, FRAGMENT_PATH)?;
            }
            Some(previous) => file::write_atomic(ctx, FRAGMENT_PATH, previous, 0o644)?,
        }

        Ok(Outcome::Done)
    });
}

/// From Ubuntu 22.10 ssh.socket's ports come from a generator run at daemon-reload; KillMode=process keeps sessions.
pub(super) fn reload_sshd(ctx: &Context) -> sys::Result<()> {
    exec(ctx, Command::new(&["systemctl", "daemon-reload"]))?;

    if systemd::active(ctx, "ssh.socket") {
        exec(ctx, Command::new(&["systemctl", "restart", "ssh.socket", "ssh.service"]))?;

        return Ok(());
    }

    if systemd::reload(ctx, "ssh").is_err() {
        return systemd::reload(ctx, "sshd");
    }

    Ok(())
}

pub(super) fn message(err: &Error) -> String {
    match err.downcast_ref::<StepError>() {
        Some(step) => step.message.clone(),
        None => err.to_string(),
    }
}
