use std::collections::BTreeSet;

use sha2::{Digest, Sha256};
use sys::{Context, file};

use crate::authorized::{Key, parse, parse_line};
use crate::encoding;

pub const BLOCK: &str = "keys";
pub const FILE_MODE: u32 = 0o600;

impl Key {
    pub fn fingerprint(&self) -> String {
        let Some(raw) = encoding::decode(&self.blob) else {
            return String::new();
        };

        format!("SHA256:{}", encoding::encode_raw(&Sha256::digest(raw)))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub path: String,
    pub owner: String,
}

/// Lines outside the marked block belong to the client and are never touched.
pub fn sync(ctx: &dyn Context, target: &Target, wanted: &[Key]) -> sys::Result<bool> {
    let (folder, name) = split(&target.path);

    // Root reads a file the user owns: a link they planted must not lead the read out of their .ssh folder.
    let current = match ctx.sys().read_file_in(folder, name) {
        Ok(current) => current,
        // A fresh server has no dev yet: harden creates it and seeds root's keys, the next sync lays the block.
        Err(error) if error.is_not_exist() && !file::exists(ctx, folder) => return Ok(false),
        Err(error) if error.is_not_exist() => Vec::new(),
        Err(error) => return Err(error),
    };

    let updated = file::with_block(&current, BLOCK, &render(wanted));
    if updated == current {
        return Ok(false);
    }

    file::write_atomic(ctx, &target.path, &updated, FILE_MODE)?;

    if target.owner.is_empty() {
        return Ok(true);
    }

    file::chown(ctx, &target.path, &target.owner, &target.owner).map(|()| true)
}

pub fn listed(ctx: &dyn Context, path: &str) -> Vec<Key> {
    file::read_block(ctx, path, BLOCK).map(|raw| parse(&raw).keys).unwrap_or_default()
}

/// Sorted and deduplicated so a reordered answer does not rewrite the file every thirty seconds.
pub fn render(wanted: &[Key]) -> Vec<u8> {
    let mut seen = BTreeSet::new();
    let mut lines: Vec<String> =
        wanted.iter().filter(|key| !key.key_type.is_empty() && seen.insert(key.blob.as_str())).map(Key::line).collect();

    lines.sort();

    if lines.is_empty() {
        return Vec::new();
    }

    format!("{}\n", lines.join("\n")).into_bytes()
}

pub fn parse_all<S: AsRef<str>>(lines: &[S]) -> (Vec<Key>, Vec<String>) {
    let mut parsed = Vec::new();
    let mut refused = Vec::new();

    for line in lines {
        let trimmed = line.as_ref().trim();
        if trimmed.is_empty() {
            continue;
        }

        match parse_line(trimmed) {
            Ok(key) => parsed.push(key),
            Err(_) => refused.push(trimmed.to_string()),
        }
    }

    (parsed, refused)
}

/// filepath.Dir and filepath.Base of the absolute, clean paths this package is handed.
pub(crate) fn split(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some(("", name)) => ("/", name),
        Some((folder, name)) => (folder, name),
        None => (".", path),
    }
}
