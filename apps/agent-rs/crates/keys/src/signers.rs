use contract::KEY_APPROVAL_RULES;
use serde::{Deserialize, Serialize};
use sys::{Context, Sys, file};
use time::{Duration, OffsetDateTime};

use crate::approval::parse_approved;
use crate::authorized::Key;
use crate::block::split;

pub const DEFAULT_PATH: &str = "/home/dev/.ssh/authorized_keys";
pub const DEFAULT_SIGNERS_PATH: &str = "/etc/pupitre/signers.json";

/// Serialises the daemon and a serve session, which both rewrite the signers and the block.
pub const DEFAULT_LOCK_PATH: &str = "/var/lib/pupitre/keys.lock";

pub const VIA_ONBOARDING: &str = "onboarding";
pub const VIA_APPROVAL: &str = "approval";
pub const VIA_MIGRATION: &str = "migration";
pub const VIA_RESET: &str = "reset";

const SIGNERS_MODE: u32 = 0o600;
pub(crate) const SIGNERS_DIR: u32 = 0o700;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Signer {
    pub public_key: String,
    pub via: String,
    pub since: String,
}

/// An approval issued before the removal cannot bring the key back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Removal {
    pub fingerprint: String,
    pub at: String,
}

/// A key enters only laid over SSH or admitted by a valid approval.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Trust {
    pub signers: Vec<Signer>,
    pub removed: Vec<Removal>,
}

/// Go reads a null list as an empty one; Save always writes both lists.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Stored {
    signers: Option<Vec<Signer>>,
    removed: Option<Vec<Removal>>,
}

/// An absent file is an empty set; an unreadable one is an error, never an empty set.
pub fn load_trust(machine: &dyn Sys, path: &str) -> sys::Result<Trust> {
    let raw = match machine.read_file(path) {
        Ok(raw) => raw,
        Err(error) if error.is_not_exist() => return Ok(Trust::default()),
        Err(error) => return Err(error),
    };

    let stored: Stored = gocompat::json::unmarshal(&raw).map_err(|error| sys::Error::message(error.to_string()))?;

    let mut signers = stored.signers.unwrap_or_default();
    signers.retain(|signer| parse_approved(&signer.public_key).is_ok());

    Ok(Trust { signers, removed: stored.removed.unwrap_or_default() })
}

impl Trust {
    /// Forgets the removals no still-valid approval could predate.
    pub fn save(&self, ctx: &dyn Context, path: &str, now: OffsetDateTime) -> sys::Result<()> {
        let horizon = now - Duration::seconds(KEY_APPROVAL_RULES.max_age_seconds);

        let stored = Trust {
            signers: self.signers.clone(),
            removed: self
                .removed
                .iter()
                .filter(|removal| gocompat::time::parse_rfc3339(&removal.at).is_some_and(|at| at > horizon))
                .cloned()
                .collect(),
        };

        let mut encoded = gocompat::json::marshal_indent(&stored, "", "  ");
        encoded.push(b'\n');

        ctx.sys().mkdir_all(split(path).0, SIGNERS_DIR)?;

        file::write_atomic(ctx, path, &encoded, SIGNERS_MODE)
    }

    pub fn keys(&self) -> Vec<Key> {
        self.signers.iter().filter_map(|signer| parse_approved(&signer.public_key).ok()).collect()
    }

    pub fn trusts(&self, fingerprint: &str) -> bool {
        self.keys().iter().any(|key| key.fingerprint() == fingerprint)
    }

    pub fn fingerprints(&self) -> Vec<String> {
        let mut fingerprints: Vec<String> = self.keys().iter().map(Key::fingerprint).collect();
        fingerprints.sort();

        fingerprints
    }

    /// A key already trusted keeps how and when it came.
    pub fn add(&mut self, key: &Key, via: &str, now: OffsetDateTime) -> bool {
        if self.trusts(&key.fingerprint()) {
            return false;
        }

        self.signers.push(Signer { public_key: key.bare(), via: via.to_string(), since: stamp(now) });

        true
    }

    pub fn drop(&mut self, fingerprint: &str, now: OffsetDateTime) -> bool {
        let before = self.signers.len();
        self.signers.retain(|signer| !parse_approved(&signer.public_key).is_ok_and(|key| key.fingerprint() == fingerprint));

        if self.signers.len() == before {
            return false;
        }

        self.forgive(fingerprint);
        self.removed.push(Removal { fingerprint: fingerprint.to_string(), at: stamp(now) });

        true
    }

    /// Laying a key again over SSH outranks any approval.
    pub fn forgive(&mut self, fingerprint: &str) -> bool {
        let before = self.removed.len();
        self.removed.retain(|removal| removal.fingerprint != fingerprint);

        self.removed.len() != before
    }

    pub fn removed_at(&self, fingerprint: &str) -> Option<OffsetDateTime> {
        self.removed
            .iter()
            .filter(|removal| removal.fingerprint == fingerprint)
            .filter_map(|removal| gocompat::time::parse_rfc3339(&removal.at))
            .max()
    }
}

pub(crate) fn stamp(now: OffsetDateTime) -> String {
    gocompat::time::rfc3339(now)
}
