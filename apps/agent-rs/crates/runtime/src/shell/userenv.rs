use std::collections::BTreeMap;
use std::sync::LazyLock;

use modules::{Context, Result};
use regex::Regex;
use sys::file;

use super::{ENV_PATH, USER};

pub const USER_ENV_DIR: &str = "/home/dev/.config/pupitre";
pub const USER_ENV_PATH: &str = "/home/dev/.config/pupitre/env";

const USER_ENV_BLOCK: &str = "pupitre-env";
const USER_ENV_HOOK: &str = "[[ -r \"$HOME/.config/pupitre/env\" ]] && source \"$HOME/.config/pupitre/env\"\n";

static EXPORT_PATTERN: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^export ([A-Z][A-Z0-9_]*)='(.*)'$"));

/// /etc/pupitre/env is root's, so a key dev's own CLIs must read goes here instead.
pub fn set_user_env(ctx: &Context, key: &str, value: &str) -> Result<bool> {
    let mut entries = read_user_env(ctx)?;

    let hooked = file::ensure_block(ctx, ENV_PATH, USER_ENV_BLOCK, USER_ENV_HOOK.as_bytes())?;
    if hooked {
        file::chown(ctx, ENV_PATH, USER, USER)?;
    }

    if entries.get(key).is_some_and(|current| current == value) {
        return Ok(hooked);
    }

    entries.insert(key.to_string(), value.to_string());
    ctx.log(&format!("user env: set {key}"));

    write_user_env(ctx, &entries)?;

    Ok(true)
}

pub fn unset_user_env(ctx: &Context, key: &str) -> Result<bool> {
    let mut entries = read_user_env(ctx)?;

    if entries.remove(key).is_none() {
        return Ok(false);
    }

    ctx.log(&format!("user env: unset {key}"));

    if !entries.is_empty() {
        write_user_env(ctx, &entries)?;

        return Ok(true);
    }

    file::remove(ctx, USER_ENV_PATH)?;
    file::remove_block(ctx, ENV_PATH, USER_ENV_BLOCK)?;

    Ok(true)
}

fn read_user_env(ctx: &Context) -> Result<BTreeMap<String, String>> {
    let raw = match ctx.sys().read_file(USER_ENV_PATH) {
        Ok(raw) => raw,
        Err(error) if error.is_not_exist() => return Ok(BTreeMap::new()),
        Err(error) => return Err(error.into()),
    };

    let entries = String::from_utf8_lossy(&raw)
        .split('\n')
        .filter_map(|line| EXPORT_PATTERN.captures(line))
        .map(|found| (found[1].to_string(), found[2].replace(r"'\''", "'")))
        .collect();

    Ok(entries)
}

fn write_user_env(ctx: &Context, entries: &BTreeMap<String, String>) -> Result<()> {
    let content: String = entries.iter().map(|(key, value)| format!("export {key}='{}'\n", value.replace('\'', r"'\''"))).collect();

    file::mkdir_owned(ctx, USER_ENV_DIR, USER, USER, 0o700)?;
    file::write_atomic(ctx, USER_ENV_PATH, content.as_bytes(), 0o600)?;
    file::chown(ctx, USER_ENV_PATH, USER, USER)?;

    Ok(())
}

#[cfg(test)]
mod tests;
