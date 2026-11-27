use gocompat::json::{is_zero, marshal_indent, nullable};
use serde::{Deserialize, Serialize};
use sys::path::join;
use time::{OffsetDateTime, UtcOffset};

use crate::context::Context;
use crate::errors::{Error, unknown_backup};
use crate::paths::{DEFAULT_KEEP, Target};
use crate::{Migration, Runner, json};

const MANIFEST_FILE: &str = "backup.json";

/// Backed up with its files so a failed batch never leaves old files under a newer revision.
const LEDGER_NAME: &str = "ledger";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Backup {
    #[serde(skip)]
    pub name: String,
    #[serde(deserialize_with = "nullable")]
    pub from: i64,
    #[serde(deserialize_with = "nullable")]
    pub to: i64,
    #[serde(deserialize_with = "nullable")]
    pub at: String,
    #[serde(skip_serializing_if = "is_zero", deserialize_with = "nullable")]
    pub agent_version: String,
    #[serde(deserialize_with = "nullable")]
    pub files: Vec<BackedUp>,
}

/// A file absent at backup time is restored by removing it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackedUp {
    #[serde(deserialize_with = "nullable")]
    pub name: String,
    #[serde(deserialize_with = "nullable")]
    pub present: bool,
}

fn backup_name(at: OffsetDateTime, from: i64) -> String {
    let at = at.to_offset(UtcOffset::UTC);

    format!("{:04}{:02}{:02}T{:02}{:02}{:02}Z-r{from}", at.year(), u8::from(at.month()), at.day(), at.hour(), at.minute(), at.second())
}

impl Runner {
    pub(crate) fn backed_up(&self, pending: &[Migration]) -> Vec<String> {
        let mut names = vec![LEDGER_NAME.to_string()];

        for migration in pending {
            for target in &migration.touches {
                if !names.iter().any(|name| name == target.name()) {
                    names.push(target.name().to_string());
                }
            }
        }

        names
    }

    fn path_of(&self, name: &str) -> String {
        if name == LEDGER_NAME {
            return self.paths.ledger.clone();
        }

        self.paths.of(&Target::named(name))
    }

    pub(crate) fn snapshot(&self, ctx: &Context, from: i64, to: i64, names: &[String]) -> Result<String, Error> {
        let mut backup = Backup {
            agent_version: self.options.agent_version.clone(),
            at: gocompat::time::rfc3339(self.now()),
            from,
            name: backup_name(self.now(), from),
            to,
            files: Vec::new(),
        };

        let dir = join(&[&self.paths.backups, &backup.name]);

        // Only a missing file marks it absent: a restore removes absent files, and one that failed to read was there.
        for name in names {
            let present = match self.sys().read_file(&self.path_of(name)) {
                Ok(raw) => {
                    ctx.write_path(&join(&[&dir, name]), &raw)?;
                    true
                }
                Err(error) if error.is_not_exist() => false,
                Err(error) => return Err(error.into()),
            };

            backup.files.push(BackedUp { name: name.clone(), present });
        }

        let mut encoded = marshal_indent(&backup, "", "  ");
        encoded.push(b'\n');

        ctx.write_path(&join(&[&dir, MANIFEST_FILE]), &encoded)?;

        Ok(backup.name)
    }

    /// Files resolve by backup name, not original path, so they land where this binary reads them today.
    pub(crate) fn restore_files(&self, ctx: &Context, name: &str) -> Result<(), Error> {
        let backup = self.backup(name)?;
        let dir = join(&[&self.paths.backups, name]);

        for file in &backup.files {
            let target = self.path_of(&file.name);

            if !file.present {
                ctx.remove_path(&target)?;

                continue;
            }

            let raw = self.sys().read_file(&join(&[&dir, &file.name]))?;
            ctx.write_path(&target, &raw)?;
        }

        Ok(())
    }

    pub fn backup(&self, name: &str) -> Result<Backup, Error> {
        let raw = self.sys().read_file(&join(&[&self.paths.backups, name, MANIFEST_FILE])).map_err(|_| unknown_backup(name))?;
        let mut backup: Backup = json::unmarshal(&raw).map_err(|_| unknown_backup(name))?;

        backup.name = name.to_string();

        Ok(backup)
    }

    fn backup_dirs(&self) -> Option<Vec<String>> {
        let entries = self.sys().read_dir(&self.paths.backups).ok()?;

        Some(entries.into_iter().filter(|entry| entry.dir).map(|entry| entry.name).collect())
    }

    /// Names start with the UTC timestamp, so a reverse string sort is newest first.
    pub fn backups(&self) -> Vec<Backup> {
        let mut names = self.backup_dirs().unwrap_or_default();
        names.sort_by(|a, b| b.cmp(a));

        names.iter().filter_map(|name| self.backup(name).ok()).collect()
    }

    pub(crate) fn prune(&self) {
        let Some(mut names) = self.backup_dirs() else {
            return;
        };

        let keep = self.keep();
        if names.len() <= keep {
            return;
        }

        names.sort();

        for name in &names[..names.len() - keep] {
            let _ = self.sys().remove_in(&self.paths.backups, name, true);
        }
    }

    fn keep(&self) -> usize {
        if self.options.keep > 0 { self.options.keep } else { DEFAULT_KEEP }
    }
}
