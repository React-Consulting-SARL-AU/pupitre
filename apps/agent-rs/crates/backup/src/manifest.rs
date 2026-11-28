use std::sync::LazyLock;

use contract::{BACKUP, BackupManifest, ErrorCode};
use regex::Regex;
use serde::Deserialize;
use time::OffsetDateTime;
use time::format_description::FormatItem;
use time::macros::format_description;

/// A backup's ID opens with its UTC second, so IDs sort as the backups were made.
pub(crate) const ID_STAMP: &[FormatItem<'static>] = format_description!("[year][month][day]T[hour][minute][second]Z");
pub(crate) const ID_STAMP_BYTES: usize = "20060102T150405Z".len();

pub static ID_PATTERN: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(&BACKUP.id_pattern));

pub fn new_id(at: OffsetDateTime) -> std::io::Result<String> {
    let mut suffix = [0; 3];
    getrandom::fill(&mut suffix).map_err(std::io::Error::other)?;

    let stamp = at.to_offset(time::UtcOffset::UTC).format(ID_STAMP).map_err(std::io::Error::other)?;

    Ok(format!("{stamp}-{}", crate::archive::hex(&suffix)))
}

/// `created_at` and every other date a backup writes: UTC, whole seconds.
pub fn stamp(at: OffsetDateTime) -> String {
    gocompat::time::rfc3339(at)
}

/// Indented as Go's MarshalIndent writes it, so the digest the platform holds is the digest of these bytes.
pub fn encode(manifest: &BackupManifest) -> Vec<u8> {
    let mut encoded = gocompat::json::marshal_indent(manifest, "", "  ");
    encoded.push(b'\n');

    encoded
}

/// The format is checked before the schema, so a newer format reads as unsupported rather than corrupt.
pub fn read_manifest(raw: &[u8]) -> Result<BackupManifest, protocol::Error> {
    #[derive(Deserialize)]
    struct Head {
        #[serde(default)]
        format: i64,
    }

    let head: Head = gocompat::json::unmarshal(raw).map_err(|error| corrupt(i18n::t!("backup.corrupt.manifest", error.to_string())))?;

    if head.format != BACKUP.format {
        return Err(protocol::Error::new(ErrorCode::BackupUnsupported, i18n::t!("backup.unsupported.format", head.format))
            .with_fix(i18n::t!("backup.unsupported.fix")));
    }

    let value = gocompat::json::decode(raw).map_err(|error| corrupt(i18n::t!("backup.corrupt.manifest", error.to_string())))?;
    contract::validate("BackupManifest", &value).map_err(|error| corrupt(i18n::t!("backup.corrupt.manifest", error.to_string())))?;

    gocompat::json::unmarshal(raw).map_err(|error| corrupt(i18n::t!("backup.corrupt.manifest", error.to_string())))
}

pub fn corrupt(message: String) -> protocol::Error {
    protocol::Error::new(ErrorCode::BackupCorrupt, message).with_fix(i18n::t!("backup.corrupt.fix"))
}

#[cfg(test)]
mod tests;
