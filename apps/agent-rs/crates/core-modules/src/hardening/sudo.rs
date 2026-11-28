use contract::{ErrorCode, SudoState};
use i18n::t;
use modules::{Context, Outcome, Result};
use serde::{Deserialize, Serialize};
use sys::{Command, NODE_LINK, Node, exec, file};

use super::harden::{effective_config, message};

pub(super) const SHADOW_PATH: &str = "/etc/shadow";

const SSH_PASSWORD_KEYS: [&str; 3] = ["passwordauthentication", "kbdinteractiveauthentication", "challengeresponseauthentication"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SudoResult {
    pub sudo: SudoState,
}

#[derive(Deserialize)]
struct SudoSecrets {
    #[serde(default)]
    password_hash: String,
}

/// Password before rule: a rule asking for a password dev does not hold would lock the client out of sudo.
pub fn set_sudo_password(ctx: &Context, name: &str, hash: &str) -> Result<SudoResult> {
    ctx.hide(&[hash]);

    refuse_ssh_passwords(ctx, name)?;
    check_agent_binary(ctx)?;

    write_password(ctx, name, hash).map_err(|err| sudo_failed(&err))?;
    restrict_sudo(ctx).map_err(|err| sudo_failed(&err))?;

    Ok(SudoResult { sudo: SudoState::Password })
}

pub(super) fn sudo_password_hash(line: &str) -> std::result::Result<String, protocol::Error> {
    let checked = contract::decode(line.as_bytes())
        .map_err(|err| err.to_string())
        .and_then(|value| contract::validate("HardenSudoSecrets", &value).map_err(|err| err.to_string()));

    if let Err(reason) = checked {
        return Err(protocol::Error::new(ErrorCode::BadRequest, t!("harden.sudo.hash.invalid", reason))
            .with_fix(t!("harden.sudo.hash.invalid.fix")));
    }

    gocompat::json::unmarshal::<SudoSecrets>(line.as_bytes())
        .map(|secrets| secrets.password_hash)
        .map_err(|err| protocol::Error::new(ErrorCode::Internal, t!("secrets.unreadable", err.to_string())))
}

/// A password for dev on an SSH server that still takes passwords would be a way in from anywhere.
fn refuse_ssh_passwords(ctx: &Context, name: &str) -> Result<()> {
    let mut open: Vec<&str> = Vec::new();

    let checked = ctx.step("check-sshd-passwords", || {
        let out = exec(ctx, Command::new(&["sshd", "-T", "-C", &format!("user={name}")]))?;
        let effective = effective_config(&out.stdout);

        for key in SSH_PASSWORD_KEYS {
            let values = effective.get(key);
            if (values.is_some() || key == "passwordauthentication") && values.map(|values| values.join(" ")).unwrap_or_default() != "no" {
                open.push(key);
            }
        }

        if !open.is_empty() {
            return Err(t!("harden.sudo.ssh.passwords", name, open.join(", ")).into());
        }

        Ok(Outcome::Done)
    });

    if !open.is_empty() {
        return Err(protocol::Error::new(ErrorCode::BadRequest, t!("harden.sudo.ssh.passwords", name, open.join(", ")))
            .with_fix(t!("harden.sudo.ssh.passwords.fix"))
            .into());
    }

    checked.map_err(|err| sudo_failed(&err).into())
}

/// dev runs this binary as root without a password, so root must own it and every folder above, unwritable by others.
fn check_agent_binary(ctx: &Context) -> Result<()> {
    let mut unsafe_reason = String::new();

    let checked = ctx.step("check-agent-binary", || {
        unsafe_reason = unsafe_binary(ctx, sudo::BINARY);
        if !unsafe_reason.is_empty() {
            return Err(t!("harden.sudo.binary.unsafe", unsafe_reason.as_str()).into());
        }

        Ok(Outcome::Done)
    });

    if !unsafe_reason.is_empty() {
        return Err(protocol::Error::new(ErrorCode::Internal, t!("harden.sudo.binary.unsafe", unsafe_reason))
            .with_fix(t!("harden.sudo.binary.unsafe.fix"))
            .into());
    }

    checked.map_err(|err| sudo_failed(&err).into())
}

pub(super) fn unsafe_binary(ctx: &Context, binary: &str) -> String {
    let mut path = binary.to_string();

    while path != "/" {
        let Some(node) = entry_of(ctx, &path) else {
            return t!("harden.sudo.binary.missing", path);
        };

        if node.kind == NODE_LINK {
            return t!("harden.sudo.binary.link", path);
        }

        match file::owner(ctx, &path) {
            Ok(owner) if owner == "root" => {}
            Ok(owner) => return t!("harden.sudo.binary.owner", path, owner),
            Err(_) => return t!("harden.sudo.binary.owner", path, ""),
        }

        let perm = node.mode & 0o777;
        if perm & 0o022 != 0 {
            return t!("harden.sudo.binary.writable", path, perm);
        }

        path = dir(&path);
    }

    String::new()
}

/// Listed from its folder so a link reads as a link, never as its target.
fn entry_of(ctx: &Context, path: &str) -> Option<Node> {
    let nodes = ctx.sys().list_in(&dir(path), ".").ok()?;

    nodes.into_iter().find(|node| node.name == base(path))
}

/// filepath.Dir for the absolute, clean paths walked here.
fn dir(path: &str) -> String {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some(("", _)) | None => "/".into(),
        Some((parent, _)) => parent.into(),
    }
}

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn write_password(ctx: &Context, name: &str, hash: &str) -> Result<()> {
    ctx.step("set-password", || {
        if held_hash(ctx, name) == hash {
            return Ok(Outcome::Skipped);
        }

        exec(ctx, Command { stdin: format!("{name}:{hash}\n").into_bytes(), ..Command::new(&["chpasswd", "-e"]) })?;

        Ok(Outcome::Done)
    })
}

fn held_hash(ctx: &Context, name: &str) -> String {
    let Ok(raw) = file::read(ctx, SHADOW_PATH) else {
        return String::new();
    };

    String::from_utf8_lossy(&raw)
        .split('\n')
        .find_map(|line| {
            let fields: Vec<&str> = line.split(':').collect();

            (fields.len() > 1 && fields[0] == name).then(|| fields[1].to_string())
        })
        .unwrap_or_default()
}

fn restrict_sudo(ctx: &Context) -> Result<()> {
    ctx.step("restrict-sudo", || {
        if file::same(ctx, sudo::PATH, sudo::RESTRICTED.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        sudo::write(ctx, sudo::RESTRICTED)?;

        Ok(Outcome::Done)
    })
}

fn sudo_failed(err: &modules::Error) -> protocol::Error {
    protocol::Error::new(ErrorCode::Internal, t!("harden.sudo.failed", message(err))).with_fix(t!("harden.sudo.failed.fix"))
}
