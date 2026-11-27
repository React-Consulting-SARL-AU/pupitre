use i18n::t;
use keys::Parsed;
use modules::{Context, Outcome, Result};
use sys::{Command, exec, file, systemd, user};

use super::ID;
use super::module::{
    AUTHORIZED_KEYS_PATH, BASHRC_PATH, CONFIG_DIR, GITCONFIG_PATH, HOME, LOCAL_BIN_DIR, LOCAL_DIR, LOCAL_SHARE_DIR, PASSWD_PATH,
    ROOT_KEYS_PATH, SHELL, SSH_DIR, SUDOERS_PATH, TIMEZONE_PATH, TMUX_PATH, USER, ZSHRC_PATH,
};
use super::templates::{TMUX_CONF, ZSHRC_BASE, bashrc_block, git_identity, zshrc_block};
use super::unit::{RESUME_UNIT, RESUME_UNIT_FILE, RESUME_UNIT_PATH, UNIT, UNIT_FILE, UNIT_PATH};

/// A failed timezone only warns: nothing depends on it, and the user must still be created after it.
pub(super) fn set_timezone(ctx: &Context) -> Result<()> {
    ctx.step("set-timezone", || {
        let zone = ctx.string("timezone");
        let content = format!("{zone}\n");
        if file::same(ctx, TIMEZONE_PATH, content.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        if let Err(err) = exec(ctx, Command::new(&["timedatectl", "set-timezone", &zone])) {
            ctx.warn(&t!("warn.system.timezone.failed", zone.as_str(), err.to_string()));

            return Ok(Outcome::Done);
        }

        file::write_atomic(ctx, TIMEZONE_PATH, content.as_bytes(), 0o644)?;

        Ok(Outcome::Done)
    })
}

pub(super) fn create_user(ctx: &Context) -> Result<()> {
    ctx.step("create-user", || {
        if !user::exists(ctx, USER) {
            user::create(ctx, USER, SHELL)?;

            return Ok(Outcome::Done);
        }

        match login_shell(ctx, USER) {
            Some(shell) if shell != SHELL => {
                exec(ctx, Command::new(&["chsh", "-s", SHELL, USER]))?;

                Ok(Outcome::Done)
            }
            _ => Ok(Outcome::Skipped),
        }
    })
}

fn login_shell(ctx: &Context, name: &str) -> Option<String> {
    let raw = file::read(ctx, PASSWD_PATH).ok()?;

    String::from_utf8_lossy(&raw).split('\n').find_map(|line| {
        let fields: Vec<&str> = line.split(':').collect();

        (fields.len() == 7 && fields[0] == name).then(|| fields[6].to_string())
    })
}

/// Opens sudo on a new server until a password is set; a server that has one keeps its restricted rule.
pub(super) fn grant_sudo(ctx: &Context) -> Result<()> {
    ctx.step("grant-sudo", || {
        if file::same(ctx, SUDOERS_PATH, sudo::RESTRICTED.as_bytes()) || file::same(ctx, SUDOERS_PATH, sudo::OPEN.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        file::write_atomic(ctx, SUDOERS_PATH, sudo::OPEN.as_bytes(), 0o440)?;

        Ok(Outcome::Done)
    })
}

pub(super) fn sudo_granted(ctx: &Context) -> bool {
    sudo::state(ctx).is_some()
}

/// A root-owned folder under ~/.local from an earlier run would keep every tool dev installs from installing.
pub(super) fn prepare_home(ctx: &Context) -> Result<()> {
    ctx.step("prepare-home", || {
        let mut outcome = Outcome::Skipped;

        // useradd leaves a home that was already there to whoever owned it.
        if file::ensure_owned(ctx, HOME, USER, USER, 0o750)? {
            outcome = Outcome::Done;
        }

        for dir in [SSH_DIR, CONFIG_DIR] {
            if file::exists(ctx, dir) {
                continue;
            }

            owned_dir(ctx, dir, 0o700)?;
            outcome = Outcome::Done;
        }

        for dir in [LOCAL_DIR, LOCAL_BIN_DIR, LOCAL_SHARE_DIR] {
            if file::ensure_owned(ctx, dir, USER, USER, 0o755)? {
                outcome = Outcome::Done;
            }
        }

        Ok(outcome)
    })
}

/// The app reaches a fresh server as root with the client's key; that key must open dev before harden closes root.
pub(super) fn seed_authorized_keys(ctx: &Context) -> Result<()> {
    ctx.step("seed-authorized-keys", || {
        let root_keys = read_keys(ctx, ROOT_KEYS_PATH)?;

        let relative = AUTHORIZED_KEYS_PATH.strip_prefix(&format!("{HOME}/")).unwrap_or(AUTHORIZED_KEYS_PATH);
        let current = match ctx.sys().read_file_in(HOME, relative) {
            Ok(current) => current,
            Err(err) if err.is_not_exist() => Vec::new(),
            Err(err) => return Err(err.into()),
        };

        let dev_keys = keys::parse(&current);
        let mut content = current;
        let mut added = 0;

        for key in &root_keys.keys {
            if key.restricted() || dev_keys.has(key) {
                continue;
            }

            if !content.is_empty() && !content.ends_with(b"\n") {
                content.push(b'\n');
            }

            content.extend_from_slice(key.line().as_bytes());
            content.push(b'\n');
            added += 1;
        }

        if added == 0 {
            return Ok(Outcome::Skipped);
        }

        ctx.log(&format!("{added} key(s) copied from root for {USER}"));

        owned_file(ctx, AUTHORIZED_KEYS_PATH, &content, 0o600)?;

        Ok(Outcome::Done)
    })
}

fn read_keys(ctx: &Context, path: &str) -> Result<Parsed> {
    match file::read(ctx, path) {
        Ok(raw) => Ok(keys::parse(&raw)),
        Err(err) if err.is_not_exist() => Ok(Parsed::default()),
        Err(err) => Err(err.into()),
    }
}

pub(super) fn create_projects_dir(ctx: &Context) -> Result<()> {
    ctx.step("create-projects-dir", || {
        let dir = ctx.string("projects_dir");
        if file::exists(ctx, &dir) {
            return Ok(Outcome::Skipped);
        }

        owned_dir(ctx, &dir, 0o755)?;

        Ok(Outcome::Done)
    })
}

pub(super) fn set_git_identity(ctx: &Context) -> Result<()> {
    ctx.step("set-git-identity", || {
        ensure_owned_block(ctx, GITCONFIG_PATH, &git_identity(&ctx.string("git_name"), &ctx.string("git_email")))
    })
}

pub(super) fn write_zshrc(ctx: &Context) -> Result<()> {
    ctx.step("write-zshrc", || {
        if !file::exists(ctx, ZSHRC_PATH) {
            file::write_atomic(ctx, ZSHRC_PATH, ZSHRC_BASE.as_bytes(), 0o644)?;
        }

        ensure_owned_block(ctx, ZSHRC_PATH, &zshrc_block(&ctx.string("projects_dir")))
    })
}

/// Bash too: the app's terminal needs the prompt markers whichever shell the client lands in.
pub(super) fn write_bashrc(ctx: &Context) -> Result<()> {
    ctx.step("write-bashrc", || ensure_owned_block(ctx, BASHRC_PATH, &bashrc_block(&ctx.string("projects_dir"))))
}

/// A link to the agent's own binary: `dev status` works over plain ssh, and nothing readable is laid on disk.
pub(super) fn link_dev(ctx: &Context) -> Result<()> {
    ctx.step("link-dev-command", || {
        if linked(ctx) {
            return Ok(Outcome::Skipped);
        }

        exec(ctx, Command::new(&["ln", "-sfn", devcli::BINARY, devcli::LINK]))?;

        Ok(Outcome::Done)
    })
}

pub(super) fn unlink_dev(ctx: &Context) -> Result<()> {
    ctx.step("remove-dev-command", || {
        if !linked(ctx) {
            return Ok(Outcome::Skipped);
        }

        exec(ctx, Command::new(&["rm", "-f", devcli::LINK]))?;

        Ok(Outcome::Done)
    })
}

pub(super) fn linked(ctx: &Context) -> bool {
    exec(ctx, Command::new(&["readlink", devcli::LINK])).is_ok_and(|out| out.stdout.trim() == devcli::BINARY)
}

pub(super) fn install_agent_unit(ctx: &Context) -> Result<()> {
    ctx.step("install-agent-unit", || {
        let same = file::same(ctx, UNIT_PATH, UNIT_FILE.as_bytes());
        if same && systemd::active(ctx, UNIT) {
            return Ok(Outcome::Skipped);
        }

        // enable --now leaves a running daemon on the unit it started with.
        let replacing = !same && file::exists(ctx, UNIT_PATH);

        systemd::write_unit(ctx, UNIT, UNIT_FILE.as_bytes())?;
        systemd::enable(ctx, UNIT)?;

        if replacing {
            systemd::restart(ctx, UNIT)?;
        }

        Ok(Outcome::Done)
    })
}

/// A oneshot of its own, outside the daemon's sandbox, brings back what was up before a boot.
pub(super) fn install_resume_unit(ctx: &Context) -> Result<()> {
    ctx.step("install-resume-unit", || {
        if file::same(ctx, RESUME_UNIT_PATH, RESUME_UNIT_FILE.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        systemd::write_unit(ctx, RESUME_UNIT, RESUME_UNIT_FILE.as_bytes())?;
        systemd::enable_later(ctx, RESUME_UNIT)?;

        Ok(Outcome::Done)
    })
}

pub(super) fn remove_resume_unit(ctx: &Context) -> Result<()> {
    remove_unit(ctx, "remove-resume-unit", RESUME_UNIT, RESUME_UNIT_PATH)
}

pub(super) fn remove_agent_unit(ctx: &Context) -> Result<()> {
    remove_unit(ctx, "remove-agent-unit", UNIT, UNIT_PATH)
}

fn remove_unit(ctx: &Context, step: &str, unit: &str, path: &str) -> Result<()> {
    ctx.step(step, || {
        if !file::exists(ctx, path) {
            return Ok(Outcome::Skipped);
        }

        if let Err(err) = systemd::disable(ctx, unit) {
            ctx.warn(&t!("warn.system.unit.stop.failed", unit, err.to_string()));
        }

        file::remove(ctx, path)?;

        Ok(Outcome::Done)
    })
}

pub(super) fn write_tmux_conf(ctx: &Context) -> Result<()> {
    ctx.step("write-tmux-conf", || {
        if file::exists(ctx, TMUX_PATH) {
            return Ok(Outcome::Skipped);
        }

        owned_file(ctx, TMUX_PATH, TMUX_CONF.as_bytes(), 0o644)?;

        Ok(Outcome::Done)
    })
}

fn ensure_owned_block(ctx: &Context, path: &str, content: &str) -> Result<Outcome> {
    if !file::ensure_block(ctx, path, ID, content.as_bytes())? {
        return Ok(Outcome::Skipped);
    }

    file::chown(ctx, path, USER, USER)?;

    Ok(Outcome::Done)
}

fn owned_file(ctx: &Context, path: &str, content: &[u8], mode: u32) -> Result<()> {
    file::write_atomic(ctx, path, content, mode)?;
    file::chown(ctx, path, USER, USER)?;

    Ok(())
}

fn owned_dir(ctx: &Context, path: &str, mode: u32) -> Result<()> {
    Ok(file::mkdir_owned(ctx, path, USER, USER, mode)?)
}
