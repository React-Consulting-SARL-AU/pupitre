use i18n::t;
use modules::{Context, Outcome, Result};
use sys::{Command, apt, exec, file, host, systemd};

use super::module::{APT_PERIODIC_PATH, FSTAB_LINE, FSTAB_PATH, LOG_ROTATION_PATH, PACKAGES, SWAP_PATH, SYSCTL_PATH};
use super::templates::{APT_PERIODIC, SYSCTL, agent_log_rotation};

const MEMORY_THRESHOLD_KB: i64 = 8 * 1024 * 1024;
const SMALL_SWAP: &str = "2G";
const LARGE_SWAP: &str = "4G";

const APT_TIMERS: [&str; 2] = ["apt-daily.timer", "apt-daily-upgrade.timer"];

/// A fresh machine often leaves dpkg half-configured after its first unattended upgrade; until repaired, every apt-get fails.
pub(super) fn repair_dpkg(ctx: &Context) -> Result<()> {
    ctx.step("repair-dpkg", || {
        if ctx.sys().run(Command::new(&["dpkg", "--audit"])).is_ok_and(|out| out.stdout.trim().is_empty()) {
            return Ok(Outcome::Skipped);
        }

        apt::fix(ctx)?;

        Ok(Outcome::Done)
    })
}

pub(super) fn install_packages(ctx: &Context) -> Result<()> {
    ctx.step("install-packages", || {
        let missing = apt::missing(ctx, &PACKAGES);
        if missing.is_empty() {
            return Ok(Outcome::Skipped);
        }

        if apt::install(ctx, &missing).is_ok() {
            return Ok(Outcome::Done);
        }

        let mut failed = Vec::new();

        for pkg in &missing {
            if let Err(err) = apt::install(ctx, &[pkg]) {
                ctx.log(&format!("{pkg} : {err}"));
                failed.push(pkg.as_str());
            }
        }

        if !failed.is_empty() {
            return Err(t!("modules.system.packages_refused", failed.join(", ")).into());
        }

        Ok(Outcome::Done)
    })
}

/// A half-made swap file is removed on the spot, or every replay would take it for a swap and skip it for ever.
pub(super) fn create_swap(ctx: &Context) -> Result<()> {
    ctx.step("create-swap", || {
        if swap_present(ctx) {
            return Ok(Outcome::Skipped);
        }

        let size = swap_size(ctx);

        for argv in [
            vec!["fallocate", "-l", size, SWAP_PATH],
            vec!["chmod", "600", SWAP_PATH],
            vec!["mkswap", SWAP_PATH],
            vec!["swapon", SWAP_PATH],
        ] {
            if let Err(err) = exec(ctx, Command::new(&argv)) {
                let _ = file::remove(ctx, SWAP_PATH);
                ctx.warn(&t!("warn.system.swap.failed", err.to_string()));

                return Ok(Outcome::Done);
            }
        }

        file::ensure_line(ctx, FSTAB_PATH, FSTAB_LINE)?;

        Ok(Outcome::Done)
    })
}

/// A swap is present when the kernel uses one or fstab enables ours at boot; a bare file at the path proves nothing.
fn swap_present(ctx: &Context) -> bool {
    if file::read(ctx, "/proc/swaps").is_ok_and(|raw| String::from_utf8_lossy(&raw).trim().split('\n').count() > 1) {
        return true;
    }

    file::read(ctx, FSTAB_PATH).is_ok_and(|raw| String::from_utf8_lossy(&raw).contains(FSTAB_LINE))
}

fn swap_size(ctx: &Context) -> &'static str {
    match host::mem_total_kb(ctx) {
        Some(kb) if kb >= MEMORY_THRESHOLD_KB => LARGE_SWAP,
        _ => SMALL_SWAP,
    }
}

pub(super) fn enable_memory_guard(ctx: &Context) -> Result<()> {
    ctx.step("enable-memory-guard", || {
        if systemd::active(ctx, "systemd-oomd") || systemd::active(ctx, "earlyoom") {
            return Ok(Outcome::Skipped);
        }

        if apt::installed(ctx, "systemd-oomd") {
            systemd::enable(ctx, "systemd-oomd")?;

            return Ok(Outcome::Done);
        }

        if !apt::installed(ctx, "earlyoom") {
            apt::install(ctx, &["earlyoom"])?;
        }

        systemd::enable(ctx, "earlyoom")?;

        Ok(Outcome::Done)
    })
}

pub(super) fn configure_unattended_upgrades(ctx: &Context) -> Result<()> {
    write_if_changed(ctx, "configure-unattended-upgrades", APT_PERIODIC_PATH, APT_PERIODIC.as_bytes(), 0o644)
}

/// In Configure, which every upgrade replays, so a server installed before the drop-in gets it too.
pub(super) fn rotate_agent_log(ctx: &Context) -> Result<()> {
    write_if_changed(ctx, "rotate-agent-log", LOG_ROTATION_PATH, agent_log_rotation().as_bytes(), 0o644)
}

pub(super) fn enable_unattended_upgrades(ctx: &Context) -> Result<()> {
    ctx.step("enable-unattended-upgrades", || {
        let mut outcome = Outcome::Skipped;

        for timer in APT_TIMERS {
            if systemd::active(ctx, timer) {
                continue;
            }

            systemd::enable(ctx, timer)?;
            outcome = Outcome::Done;
        }

        Ok(outcome)
    })
}

pub(super) fn raise_system_limits(ctx: &Context) -> Result<()> {
    ctx.step("raise-system-limits", || {
        if file::same(ctx, SYSCTL_PATH, SYSCTL.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        file::write_atomic(ctx, SYSCTL_PATH, SYSCTL.as_bytes(), 0o644)?;
        exec(ctx, Command::new(&["sysctl", "-q", "-p", SYSCTL_PATH]))?;

        Ok(Outcome::Done)
    })
}

fn write_if_changed(ctx: &Context, step: &str, path: &str, content: &[u8], mode: u32) -> Result<()> {
    ctx.step(step, || {
        if file::same(ctx, path, content) {
            return Ok(Outcome::Skipped);
        }

        file::write_atomic(ctx, path, content, mode)?;

        Ok(Outcome::Done)
    })
}
