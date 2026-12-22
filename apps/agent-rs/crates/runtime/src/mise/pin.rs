use std::collections::BTreeMap;

use modules::Result;
use sys::{file, user};

use super::{PROGRAM, runtime_of};
use crate::shell::USER;

/// Read first by mise and meant to stay out of git: what a project runs on, whatever the repository declares.
pub const LOCAL_CONFIG: &str = "mise.local.toml";

const EXCLUDE_BLOCK: &str = "runtimes";

/// The file is the agent's alone: git is told to ignore it, mise to trust it.
pub fn pin(ctx: &dyn sys::Context, root: &str, runtimes: &BTreeMap<String, String>) -> Result<bool> {
    let path = format!("{root}/{LOCAL_CONFIG}");

    if runtimes.is_empty() {
        return Ok(file::remove(ctx, &path)?);
    }

    let content = local_config(runtimes)?;

    if file::same(ctx, &path, &content) {
        return Ok(false);
    }

    file::write_atomic(ctx, &path, &content, 0o644)?;
    file::chown(ctx, &path, USER, USER)?;
    exclude(ctx, root)?;
    trust(ctx, root)?;

    Ok(true)
}

pub fn trust(ctx: &dyn sys::Context, root: &str) -> Result<()> {
    let path = format!("{root}/{LOCAL_CONFIG}");

    if file::exists(ctx, &path) {
        user::run(ctx, USER, &[PROGRAM, "trust", &path])?;
    }

    Ok(())
}

fn local_config(runtimes: &BTreeMap<String, String>) -> Result<Vec<u8>> {
    let mut out = String::from("[tools]\n");

    for (tool, major) in runtimes {
        let Some(runtime) = runtime_of(tool) else {
            return Err(format!("mise: {tool} is not a runtime").into());
        };

        out.push_str(&format!("{tool} = \"{}\"\n", runtime.spec(major)));
    }

    Ok(out.into_bytes())
}

/// .git/info/exclude hides the file for this clone alone, so the repository never learns of it.
fn exclude(ctx: &dyn sys::Context, root: &str) -> Result<()> {
    if !file::exists(ctx, &format!("{root}/.git")) {
        return Ok(());
    }

    file::mkdir_owned(ctx, &format!("{root}/.git/info"), USER, USER, 0o755)?;

    let excluded = format!("{root}/.git/info/exclude");
    if file::ensure_block(ctx, &excluded, EXCLUDE_BLOCK, format!("/{LOCAL_CONFIG}\n").as_bytes())? {
        file::chown(ctx, &excluded, USER, USER)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests;
