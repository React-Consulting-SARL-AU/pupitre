use sys::{Context, file};
use time::OffsetDateTime;

use crate::approval::parse_approved;
use crate::authorized::Key;
use crate::block::{Target, split, sync};
use crate::error::Error;
use crate::signers::{SIGNERS_DIR, Signer, Trust, VIA_RESET, stamp};

pub fn parse_public(line: &str) -> Result<Key, Error> {
    let trimmed = line.trim();
    if trimmed.contains(['\r', '\n']) {
        return Err(Error::KeyRefused);
    }

    let fields: Vec<&str> = trimmed.split_whitespace().collect();
    if fields.len() < 2 {
        return Err(Error::KeyRefused);
    }

    parse_approved(&format!("{} {}", fields[0], fields[1]))
}

/// The way back when every device is lost, run from the hosting console: block and trust keep exactly one key.
pub fn reset(ctx: &dyn Context, target: &Target, signers_path: &str, key: &Key, now: OffsetDateTime) -> sys::Result<()> {
    if !target.owner.is_empty() {
        file::mkdir_owned(ctx, split(&target.path).0, &target.owner, &target.owner, SIGNERS_DIR)?;
    }

    let trust =
        Trust { signers: vec![Signer { public_key: key.bare(), via: VIA_RESET.to_string(), since: stamp(now) }], removed: Vec::new() };
    trust.save(ctx, signers_path, now)?;

    sync(ctx, target, &[Key { key_type: key.key_type.clone(), blob: key.blob.clone(), ..Key::default() }]).map(|_| ())
}
