use std::collections::{BTreeMap, BTreeSet};

use modules::{Context, Outcome, Result};
use sys::{env, file};

pub const SHAPE: &str = r"^[A-Za-z0-9 ._-]+:.+$";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provider {
    pub name: String,
    pub key: String,
}

impl Provider {
    pub fn env_key(&self, prefix: &str) -> String {
        format!("{prefix}{}_API_KEY", self.name)
    }
}

pub fn parse(entries: &[String]) -> Vec<Provider> {
    let mut seen = BTreeMap::new();

    for entry in entries {
        let Some((name, key)) = entry.trim().split_once(':') else {
            continue;
        };

        let (name, key) = (normalize(name), key.trim());
        if name.is_empty() || key.is_empty() {
            continue;
        }

        seen.insert(name.clone(), Provider { name, key: key.to_string() });
    }

    seen.into_values().collect()
}

fn normalize(name: &str) -> String {
    let mut out = String::new();

    for letter in name.trim().chars().map(upper) {
        match letter {
            'A'..='Z' | '0'..='9' => out.push(letter),
            '-' | '_' | ' ' | '.' => out.push('_'),
            _ => {}
        }
    }

    out.trim_matches('_').to_string()
}

/// Go's strings.ToUpper maps rune by rune: a letter whose capital takes two runes, as ß, stays as it was.
fn upper(letter: char) -> char {
    let mut capitals = letter.to_uppercase();

    match (capitals.next(), capitals.next()) {
        (Some(capital), None) => capital,
        _ => letter,
    }
}

/// Also unsets the prefixed keys the form no longer names, so a withdrawn vendor leaves nothing behind.
pub fn store(ctx: &dyn sys::Context, prefix: &str, found: &[Provider]) -> Result<bool> {
    let mut changed = false;
    let mut kept = BTreeSet::new();

    for entry in found {
        kept.insert(entry.env_key(prefix));

        changed = env::set(ctx, &entry.env_key(prefix), &entry.key)? || changed;
    }

    for key in env::keys(ctx)? {
        if !key.starts_with(prefix) || kept.contains(&key) {
            continue;
        }

        changed = env::unset(ctx, &key)? || changed;
    }

    Ok(changed)
}

pub fn write_step(ctx: &Context, content: &[u8], dir: &str, path: &str, owner: &str) -> Result<bool> {
    let mut rewritten = false;

    ctx.step("write-providers", || {
        if file::same(ctx, path, content) {
            return Ok(Outcome::Skipped);
        }

        rewritten = true;

        ctx.sys().mkdir_all(dir, 0o700)?;
        file::chown(ctx, dir, owner, owner)?;
        file::write_atomic(ctx, path, content, 0o600)?;
        file::chown(ctx, path, owner, owner)?;

        Ok(Outcome::Done)
    })?;

    Ok(rewritten)
}

/// The service page reveals the keys from /etc/pupitre/env, not from the agent's own file.
pub fn store_step(ctx: &Context, prefix: &str, found: &[Provider]) -> Result<()> {
    ctx.step("store-providers", || if store(ctx, prefix, found)? { Ok(Outcome::Done) } else { Ok(Outcome::Skipped) })
}

pub fn render(found: &[Provider], prefix: &str) -> Vec<u8> {
    found.iter().map(|entry| format!("{}={}\n", entry.env_key(prefix), entry.key)).collect::<String>().into_bytes()
}
