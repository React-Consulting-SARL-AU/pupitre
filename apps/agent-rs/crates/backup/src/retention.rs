use std::io::{self, Read};
use std::time::Duration;
use std::{error, fmt};

use contract::BACKUP_MANIFEST_KEY;
use serde::Deserialize;
use time::{OffsetDateTime, PrimitiveDateTime};

use crate::manifest::{ID_PATTERN, ID_STAMP, ID_STAMP_BYTES};

/// An upload that has not written its manifest in a day never will.
const ABANDONED_AFTER: time::Duration = time::Duration::hours(24);
const MANIFEST_LIMIT: usize = 4 << 20;
/// A manifest is kilobytes: a bucket that takes longer has stalled.
const MANIFEST_DEADLINE: Duration = Duration::from_secs(2 * 60);

#[derive(Debug)]
pub enum ManifestError {
    Bucket(s3::Error),
    Read(io::Error),
    TooLarge,
}

impl ManifestError {
    pub fn kind(&self) -> s3::Kind {
        match self {
            ManifestError::Bucket(error) => error.kind(),
            ManifestError::Read(_) | ManifestError::TooLarge => s3::Kind::Other,
        }
    }
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::Bucket(error) => error.fmt(f),
            ManifestError::Read(error) => error.fmt(f),
            ManifestError::TooLarge => f.write_str("the manifest is larger than any this agent writes"),
        }
    }
}

impl error::Error for ManifestError {}

/// A backup found under the server's prefix; without a manifest, an upload that never finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub id: String,
    pub trigger: String,
    pub manifest: bool,
}

/// Only scheduled backups count against keep; manual ones stay, and day-old manifestless uploads go.
pub fn expired(mut found: Vec<Held>, current: &str, keep: i64, now: OffsetDateTime) -> Vec<Held> {
    found.sort_by(|a, b| b.id.cmp(&a.id));

    let mut going = Vec::new();
    let mut scheduled = 0;

    for backup in found {
        if !backup.manifest {
            if made_at(&backup.id).is_some_and(|at| now - at > ABANDONED_AFTER) && backup.id != current {
                going.push(backup);
            }

            continue;
        }

        if backup.trigger == contract::BACKUP_TRIGGER_SCHEDULE {
            scheduled += 1;

            if scheduled > keep && backup.id != current {
                going.push(backup);
            }
        }
    }

    going
}

fn made_at(id: &str) -> Option<OffsetDateTime> {
    Some(PrimitiveDateTime::parse(id.get(..ID_STAMP_BYTES)?, ID_STAMP).ok()?.assume_utc())
}

pub fn list_backups(client: &s3::Client, prefix: &str) -> Result<Vec<Held>, ManifestError> {
    let (_, prefixes) = client.list(prefix, "/").map_err(ManifestError::Bucket)?;
    let mut found = Vec::new();

    for entry in prefixes {
        let id = entry.strip_prefix(prefix).unwrap_or(&entry);
        let id = id.strip_suffix('/').unwrap_or(id);
        if !ID_PATTERN.is_match(id) {
            continue;
        }

        match trigger_of(client, &format!("{prefix}{id}")) {
            Err(error) if error.kind() == s3::Kind::NoKey => found.push(Held { id: id.into(), trigger: String::new(), manifest: false }),
            Err(error) => return Err(error),
            Ok(trigger) => found.push(Held { id: id.into(), trigger, manifest: true }),
        }
    }

    Ok(found)
}

/// An unreadable manifest yields no trigger, so nothing is pruned on it.
fn trigger_of(client: &s3::Client, key: &str) -> Result<String, ManifestError> {
    #[derive(Deserialize)]
    struct Head {
        #[serde(default)]
        trigger: String,
    }

    let raw = fetch_manifest(client, key)?;

    Ok(gocompat::json::unmarshal::<Head>(&raw).map(|head| head.trigger).unwrap_or_default())
}

pub fn fetch_manifest(client: &s3::Client, key: &str) -> Result<Vec<u8>, ManifestError> {
    let body = client.get(&format!("{key}/{BACKUP_MANIFEST_KEY}"), MANIFEST_DEADLINE).map_err(ManifestError::Bucket)?;

    let mut raw = Vec::new();
    body.take(MANIFEST_LIMIT as u64 + 1).read_to_end(&mut raw).map_err(ManifestError::Read)?;

    if raw.len() > MANIFEST_LIMIT {
        return Err(ManifestError::TooLarge);
    }

    Ok(raw)
}

/// Deletes every object under the prefix and says how many there were.
pub fn remove(client: &s3::Client, prefix: &str) -> Result<usize, s3::Error> {
    let (objects, _) = client.list(prefix, "")?;

    for object in &objects {
        client.delete(&object.key)?;
    }

    Ok(objects.len())
}

pub fn abort_abandoned(client: &s3::Client, prefix: &str, now: OffsetDateTime) -> Result<(), s3::Error> {
    for upload in client.uploads(prefix)? {
        if now - upload.initiated > ABANDONED_AFTER {
            client.abort(&upload.key, &upload.upload_id)?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests;
