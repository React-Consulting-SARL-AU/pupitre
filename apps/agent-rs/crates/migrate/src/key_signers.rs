use std::collections::BTreeSet;

use gocompat::json::{Map, Value};
use gocompat::sprintf;
use sys::path::{base, dir};

use crate::Target;
use crate::context::{Context, Refusal};

/// Frozen with this migration: the key types a device could hold when approvals arrived.
const GRANDFATHERED_TYPES: [&str; 4] = ["ssh-ed25519", "ecdsa-sha2-nistp256", "ecdsa-sha2-nistp384", "ecdsa-sha2-nistp521"];

/// Existing keys able to sign become the first signers so the update locks nobody out; RSA keys still open, never sign.
pub(crate) fn key_signers(ctx: &Context) -> Result<(), Refusal> {
    if ctx.exists(&Target::SIGNERS) {
        return Ok(());
    }

    let path = ctx.paths.resolved().keys;

    let raw = match ctx.sys().read_file_in(&dir(&path), &base(&path)) {
        Ok(raw) => raw,
        Err(error) => {
            ctx.log(&sprintf!("no signer seeded, %s unread: %s", &path, error.to_string()));

            return Ok(());
        }
    };

    let Some(block) = sys::file::block_of(&raw, keys::BLOCK) else {
        return Ok(());
    };

    let since = gocompat::time::rfc3339(ctx.now());
    let mut seen = BTreeSet::new();
    let mut signers = Vec::new();

    for line in String::from_utf8_lossy(&block).split('\n') {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 2 || !GRANDFATHERED_TYPES.contains(&fields[0]) {
            continue;
        }

        let Ok(key) = keys::parse_approved(&format!("{} {}", fields[0], fields[1])) else {
            continue;
        };

        if !seen.insert(key.blob.clone()) {
            continue;
        }

        signers.push(Value::Object(Map::from_iter([
            ("public_key".to_string(), Value::from(key.bare())),
            ("via".to_string(), Value::from(keys::VIA_MIGRATION)),
            ("since".to_string(), Value::from(since.clone())),
        ])));
    }

    if signers.is_empty() {
        return Ok(());
    }

    ctx.set_json(
        &Target::SIGNERS,
        &Map::from_iter([("signers".to_string(), Value::Array(signers)), ("removed".to_string(), Value::Array(Vec::new()))]),
    )
}
