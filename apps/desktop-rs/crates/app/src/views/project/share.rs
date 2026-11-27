//! The `Include` line an editor's first open asks for, laid by Settings › SSH's own writer
//! (`views::settings::ssh_share`): one place reads and writes the reader's `~/.ssh/config`.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{App, Global};

use crate::fleet::ssh_config;
use crate::runtime::{Runtime, Source};
use crate::views::settings::ssh_share::{share_at, shared_at};

/// Where the reader's `ssh` learns the app's servers; the demo keeps the gesture in memory.
pub trait SshShare: Send + Sync {
    /// The file named in the question before the line is added.
    fn user_config(&self) -> String;
    fn shared(&self) -> bool;
    fn share(&self) -> io::Result<()>;
}

pub struct FileShare {
    pub user_config: PathBuf,
    pub app_config: PathBuf,
}

impl FileShare {
    fn app_config(&self) -> String {
        self.app_config.to_string_lossy().into_owned()
    }
}

impl SshShare for FileShare {
    fn user_config(&self) -> String {
        self.user_config.display().to_string()
    }

    fn shared(&self) -> bool {
        shared_at(&self.user_config, &self.app_config())
    }

    fn share(&self) -> io::Result<()> {
        share_at(&self.user_config, &self.app_config(), true).map(drop)
    }
}

#[derive(Default)]
pub struct HeldShare(AtomicBool);

impl SshShare for HeldShare {
    fn user_config(&self) -> String {
        "~/.ssh/config".to_owned()
    }

    fn shared(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    fn share(&self) -> io::Result<()> {
        self.0.store(true, Ordering::Relaxed);
        Ok(())
    }
}

#[derive(Clone)]
pub struct Shared(pub Arc<dyn SshShare>);

impl Global for Shared {}

/// The reader's file next to the app's own `ssh/config`; made once per run.
pub fn ssh_share(cx: &mut App) -> Arc<dyn SshShare> {
    if let Some(held) = cx.try_global::<Shared>() {
        return held.0.clone();
    }

    let home = std::env::var_os("HOME").map(PathBuf::from);
    // Only our own folder writes the reader's file, as Settings › SSH does; the others keep it for the run.
    let share: Arc<dyn SshShare> = match (&Runtime::get(cx).source, home) {
        (Source::Own(folder), Some(home)) => Arc::new(FileShare {
            user_config: home.join(".ssh").join("config"),
            app_config: ssh_config(folder),
        }),
        _ => Arc::new(HeldShare::default()),
    };

    cx.set_global(Shared(share.clone()));
    share
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_share_lays_the_line_once_in_the_readers_file() {
        let home = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let share = FileShare {
            user_config: home.path().join(".ssh").join("config"),
            app_config: PathBuf::from("/Users/me/Library/Application Support/Pupitre/ssh/config"),
        };

        assert!(!share.shared());
        share.share().unwrap_or_else(|error| panic!("{error}"));
        assert!(share.shared());
    }
}
