use std::collections::BTreeMap;
use std::sync::LazyLock;

use gocompat::sprintf;
use regex::Regex;

use crate::real::path::dir;
use crate::{Context, Error, Result};

pub const PATH: &str = "/etc/pupitre/env";

pub const DOMAIN_KEY: &str = "PUPITRE_DOMAIN";

/// What the exposure module puts around the names on the web, for the registry to read.
pub const NAME_PREFIX_KEY: &str = "PUPITRE_NAME_PREFIX";
pub const NAME_SUFFIX_KEY: &str = "PUPITRE_NAME_SUFFIX";

/// "project:port" pairs: which project runs on a JVM, and on which port, is the machine's to say, never guessed.
pub const DEBUG_PORTS_KEY: &str = "PUPITRE_DEBUG_PORTS";

static KEY_PATTERN: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^[A-Z][A-Z0-9_]*$"));

pub fn get(ctx: &dyn Context, key: &str) -> Result<Option<String>> {
    Ok(read(ctx)?.remove(key))
}

pub fn keys(ctx: &dyn Context) -> Result<Vec<String>> {
    Ok(read(ctx)?.into_keys().collect())
}

pub fn set(ctx: &dyn Context, key: &str, value: &str) -> Result<bool> {
    if !KEY_PATTERN.is_match(key) {
        return Err(Error::message(sprintf!("invalid environment key: %q", key)));
    }

    if value.contains(['\n', '\r']) {
        return Err(Error::message(format!("the value of {key} cannot contain a newline")));
    }

    let mut entries = read(ctx)?;
    if entries.get(key).is_some_and(|current| current == value) {
        return Ok(false);
    }

    entries.insert(key.to_string(), value.to_string());
    ctx.log(&format!("env: set {key}"));

    write(ctx, &entries).map(|()| true)
}

pub fn unset(ctx: &dyn Context, key: &str) -> Result<bool> {
    let mut entries = read(ctx)?;
    if entries.remove(key).is_none() {
        return Ok(false);
    }

    ctx.log(&format!("env: unset {key}"));

    write(ctx, &entries).map(|()| true)
}

fn read(ctx: &dyn Context) -> Result<BTreeMap<String, String>> {
    let raw = match ctx.sys().read_file(PATH) {
        Ok(raw) => raw,
        Err(err) if err.is_not_exist() => return Ok(BTreeMap::new()),
        Err(err) => return Err(err),
    };

    let text = String::from_utf8_lossy(&raw);

    Ok(text
        .split('\n')
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| KEY_PATTERN.is_match(key))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect())
}

fn write(ctx: &dyn Context, entries: &BTreeMap<String, String>) -> Result<()> {
    let content: String = entries.iter().map(|(key, value)| format!("{key}={value}\n")).collect();

    ctx.sys().mkdir_all(&dir(PATH), 0o700)?;

    ctx.sys().write_file(PATH, content.as_bytes(), 0o600)
}

#[cfg(test)]
mod tests;
