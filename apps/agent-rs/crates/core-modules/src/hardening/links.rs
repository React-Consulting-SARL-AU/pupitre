use i18n::t;
use modules::{Context, Outcome, Result};
use sys::{Command, exec, file};

pub(super) const LINKS_PATH: &str = "/etc/sysctl.d/60-pupitre-links.conf";
pub(super) const LINKS_SYSCTL: &str = "fs.protected_hardlinks = 1\nfs.protected_symlinks = 1\n";

const READ_ONLY: &str = "Read-only file system";
const LINK_KNOBS: [&str; 2] = ["/proc/sys/fs/protected_hardlinks", "/proc/sys/fs/protected_symlinks"];

/// Root acts on dev's files, so the kernel must refuse a link dev plants to a file of root's.
pub(super) fn protect_links(ctx: &Context) -> Result<()> {
    ctx.once("protect-links", || {
        ctx.step("protect-links", || {
            let written = write_links_sysctl(ctx)?;

            if links_protected(ctx) {
                return Ok(done_if(written));
            }

            if let Err(err) = exec(ctx, Command::new(&["sysctl", "-q", "-p", LINKS_PATH])) {
                if !err.to_string().contains(READ_ONLY) {
                    return Err(err.into());
                }

                ctx.warn(&t!("warn.hardening.links.deferred", LINKS_PATH));

                return Ok(done_if(written));
            }

            Ok(Outcome::Done)
        })
    })
}

fn write_links_sysctl(ctx: &Context) -> Result<bool> {
    if file::same(ctx, LINKS_PATH, LINKS_SYSCTL.as_bytes()) {
        return Ok(false);
    }

    file::write_atomic(ctx, LINKS_PATH, LINKS_SYSCTL.as_bytes(), 0o644)?;

    Ok(true)
}

fn links_protected(ctx: &Context) -> bool {
    LINK_KNOBS.iter().all(|knob| file::read(ctx, knob).is_ok_and(|value| String::from_utf8_lossy(&value).trim() == "1"))
}

pub(super) fn done_if(changed: bool) -> Outcome {
    if changed { Outcome::Done } else { Outcome::Skipped }
}

pub(super) fn remove_links_sysctl(ctx: &Context) -> Result<()> {
    ctx.step("remove-link-protections", || Ok(done_if(file::remove(ctx, LINKS_PATH)?)))
}
