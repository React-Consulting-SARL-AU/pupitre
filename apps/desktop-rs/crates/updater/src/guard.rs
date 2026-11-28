use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
struct Pending {
    version: String,
    previous: PathBuf,
    starts: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum StartVerdict {
    Normal,
    /// The new version's first start: call `confirm` once the window is up, or the next start rolls back.
    Trial,
    RollBack {
        previous: PathBuf,
    },
    RolledBack {
        refused: String,
    },
}

/// One file beside the app's data: written by the installer before relaunch, read at every start.
pub struct LaunchGuard {
    record: PathBuf,
}

impl LaunchGuard {
    pub fn new(record: impl Into<PathBuf>) -> Self {
        Self {
            record: record.into(),
        }
    }

    pub fn arm(&self, version: &str, previous: &Path) -> std::io::Result<()> {
        self.write(&Pending {
            version: version.to_owned(),
            previous: previous.to_owned(),
            starts: 0,
        })
    }

    fn write(&self, pending: &Pending) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(pending).map_err(std::io::Error::other)?;

        std::fs::write(&self.record, bytes)
    }

    pub fn confirm(&self) -> std::io::Result<()> {
        match std::fs::remove_file(&self.record) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    pub fn on_start(&self, running: &str) -> std::io::Result<StartVerdict> {
        let Ok(bytes) = std::fs::read(&self.record) else {
            return Ok(StartVerdict::Normal);
        };
        let Ok(mut pending) = serde_json::from_slice::<Pending>(&bytes) else {
            self.confirm()?;
            return Ok(StartVerdict::Normal);
        };

        if pending.version != running {
            self.confirm()?;
            return Ok(StartVerdict::RolledBack {
                refused: pending.version,
            });
        }

        if pending.starts > 0 {
            return Ok(StartVerdict::RollBack {
                previous: pending.previous,
            });
        }

        pending.starts += 1;
        self.write(&pending)?;

        Ok(StartVerdict::Trial)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(folder: &tempfile::TempDir) -> LaunchGuard {
        LaunchGuard::new(folder.path().join("update-pending.json"))
    }

    #[test]
    fn without_a_pending_update_a_start_is_normal() {
        let folder = tempfile::tempdir().expect("tempdir");

        assert_eq!(
            guard(&folder).on_start("3.0.0").ok(),
            Some(StartVerdict::Normal)
        );
    }

    #[test]
    fn a_confirmed_first_start_keeps_the_new_version() {
        let folder = tempfile::tempdir().expect("tempdir");
        let guard = guard(&folder);

        guard
            .arm("3.0.0", Path::new("/Applications/.Pupitre-2.7.0.app"))
            .expect("arm");

        assert_eq!(guard.on_start("3.0.0").ok(), Some(StartVerdict::Trial));
        guard.confirm().expect("confirm");
        assert_eq!(guard.on_start("3.0.0").ok(), Some(StartVerdict::Normal));
    }

    #[test]
    fn a_second_start_without_confirmation_rolls_back() {
        let folder = tempfile::tempdir().expect("tempdir");
        let guard = guard(&folder);
        let previous = Path::new("/Applications/.Pupitre-2.7.0.app");

        guard.arm("3.0.0", previous).expect("arm");
        guard.on_start("3.0.0").expect("first");

        assert_eq!(
            guard.on_start("3.0.0").ok(),
            Some(StartVerdict::RollBack {
                previous: previous.to_owned()
            })
        );
    }

    #[test]
    fn the_restored_version_learns_which_one_was_refused_once() {
        let folder = tempfile::tempdir().expect("tempdir");
        let guard = guard(&folder);

        guard.arm("3.0.0", Path::new("/old")).expect("arm");

        assert_eq!(
            guard.on_start("2.7.0").ok(),
            Some(StartVerdict::RolledBack {
                refused: "3.0.0".into()
            })
        );
        assert_eq!(guard.on_start("2.7.0").ok(), Some(StartVerdict::Normal));
    }

    #[test]
    fn a_corrupt_record_is_dropped() {
        let folder = tempfile::tempdir().expect("tempdir");
        let guard = guard(&folder);

        std::fs::write(folder.path().join("update-pending.json"), b"{").expect("write");

        assert_eq!(guard.on_start("3.0.0").ok(), Some(StartVerdict::Normal));
    }
}
