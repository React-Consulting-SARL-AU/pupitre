use contract::{FieldProblem, Manifest, ServiceState};
use modules::{Context, Outcome, Preflighter, Result, Status, directory_occupied, problems, timezone_unknown};
use runtime::home_path;
use sys::{apt, file};

use super::ID;
use super::machine::{
    configure_unattended_upgrades, create_swap, enable_memory_guard, enable_unattended_upgrades, install_packages, raise_system_limits,
    repair_dpkg, rotate_agent_log,
};
use super::manifest::manifest;
use super::unit::{UNIT_FILE, UNIT_PATH};
use super::user::{
    create_projects_dir, create_user, grant_sudo, install_agent_unit, install_resume_unit, link_dev, linked, prepare_home,
    remove_agent_unit, remove_resume_unit, seed_authorized_keys, set_git_identity, set_timezone, sudo_granted, unlink_dev, write_bashrc,
    write_tmux_conf, write_zshrc,
};

pub const USER: &str = "dev";
pub const HOME: &str = runtime::shell::HOME;
pub const PROJECTS_DIR: &str = home_path!("/projects");
pub const SHELL: &str = sys::user::SHELL;

pub(super) const SUDOERS_PATH: &str = sudo::PATH;
pub(super) const SYSCTL_PATH: &str = "/etc/sysctl.d/99-pupitre.conf";
pub(super) const APT_PERIODIC_PATH: &str = "/etc/apt/apt.conf.d/52pupitre";
pub(super) const LOG_ROTATION_PATH: &str = "/etc/logrotate.d/pupitre";
pub(super) const TIMEZONE_PATH: &str = "/etc/timezone";
pub(super) const SWAP_PATH: &str = "/swapfile";
pub(super) const FSTAB_PATH: &str = "/etc/fstab";
pub(super) const FSTAB_LINE: &str = "/swapfile none swap sw 0 0";
pub(super) const PASSWD_PATH: &str = "/etc/passwd";
const OS_RELEASE_PATH: &str = "/etc/os-release";
pub(super) const ZSHRC_PATH: &str = home_path!("/.zshrc");
pub(super) const BASHRC_PATH: &str = home_path!("/.bashrc");
pub(super) const TMUX_PATH: &str = home_path!("/.tmux.conf");
pub(super) const GITCONFIG_PATH: &str = home_path!("/.gitconfig");
pub(super) const SSH_DIR: &str = home_path!("/.ssh");
pub(super) const CONFIG_DIR: &str = home_path!("/.config");
pub(super) const LOCAL_DIR: &str = home_path!("/.local");
pub(super) const LOCAL_BIN_DIR: &str = home_path!("/.local/bin");
pub(super) const LOCAL_SHARE_DIR: &str = home_path!("/.local/share");
pub(super) const AUTHORIZED_KEYS_PATH: &str = home_path!("/.ssh/authorized_keys");
pub(super) const ROOT_KEYS_PATH: &str = "/root/.ssh/authorized_keys";

pub const PACKAGES: [&str; 12] =
    ["ca-certificates", "curl", "jq", "git", "tmux", "zsh", "unzip", "rsync", "build-essential", "ufw", "fail2ban", "unattended-upgrades"];

type StepFn = fn(&Context) -> Result<()>;

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }

    /// Installed means dev exists, so a package added to the list since still reaches the machine on its next upgrade.
    fn check(&self, ctx: &Context) -> Result<Status> {
        if !sys::user::exists(ctx, USER) {
            return Ok(Status::default());
        }

        Ok(Status {
            installed: true,
            configured: sudo_granted(ctx)
                && file::has_block(ctx, ZSHRC_PATH, ID)
                && file::has_block(ctx, BASHRC_PATH, ID)
                && linked(ctx)
                && file::same(ctx, UNIT_PATH, UNIT_FILE.as_bytes()),
            version: os_version(ctx),
            ..Status::default()
        })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        sequence(
            ctx,
            &[
                repair_dpkg,
                install_packages,
                create_swap,
                enable_memory_guard,
                configure_unattended_upgrades,
                enable_unattended_upgrades,
                raise_system_limits,
            ],
        )
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        sequence(
            ctx,
            &[
                set_timezone,
                create_user,
                grant_sudo,
                prepare_home,
                seed_authorized_keys,
                create_projects_dir,
                set_git_identity,
                write_zshrc,
                write_bashrc,
                write_tmux_conf,
                link_dev,
                install_agent_unit,
                install_resume_unit,
                rotate_agent_log,
            ],
        )
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        install_packages(ctx)?;

        ctx.step("upgrade-packages", || {
            let before = versions(ctx)?;

            // apt-get install takes an installed package to its candidate: one call for the whole list.
            apt::install(ctx, &PACKAGES)?;

            if versions(ctx)? == before {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        self.configure(ctx)
    }

    /// dev, the packages, the swap and the memory guard stay: they hold the client's work and keep the machine healthy.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        remove_file(ctx, "revoke-sudo", SUDOERS_PATH)?;
        remove_file(ctx, "remove-system-limits", SYSCTL_PATH)?;
        remove_file(ctx, "remove-unattended-upgrades-config", APT_PERIODIC_PATH)?;
        remove_file(ctx, "remove-log-rotation", LOG_ROTATION_PATH)?;
        remove_block(ctx, "remove-zshrc-block", ZSHRC_PATH)?;
        remove_block(ctx, "remove-bashrc-block", BASHRC_PATH)?;
        unlink_dev(ctx)?;
        remove_resume_unit(ctx)?;
        remove_agent_unit(ctx)?;

        remove_block(ctx, "remove-git-identity", GITCONFIG_PATH)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Unknown };

        Ok(status)
    }
}

impl Preflighter for Module {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem> {
        problems([timezone_unknown(ctx, "timezone"), directory_occupied(ctx, "projects_dir")])
    }
}

fn versions(ctx: &Context) -> Result<Vec<String>> {
    PACKAGES.iter().map(|pkg| Ok(apt::version(ctx, pkg)?)).collect()
}

fn sequence(ctx: &Context, steps: &[StepFn]) -> Result<()> {
    steps.iter().try_for_each(|step| step(ctx))
}

fn remove_file(ctx: &Context, step: &str, path: &str) -> Result<()> {
    ctx.step(step, || Ok(if file::remove(ctx, path)? { Outcome::Done } else { Outcome::Skipped }))
}

fn remove_block(ctx: &Context, step: &str, path: &str) -> Result<()> {
    ctx.step(step, || Ok(if file::remove_block(ctx, path, ID)? { Outcome::Done } else { Outcome::Skipped }))
}

fn os_version(ctx: &Context) -> String {
    let Ok(raw) = file::read(ctx, OS_RELEASE_PATH) else {
        return String::new();
    };

    String::from_utf8_lossy(&raw)
        .split('\n')
        .find_map(|line| line.strip_prefix("PRETTY_NAME=").map(|value| value.trim_matches('"').to_string()))
        .unwrap_or_default()
}
