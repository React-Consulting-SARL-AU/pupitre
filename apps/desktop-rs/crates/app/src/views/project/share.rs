//! Electron's `ssh-share.ts`: the one `Include` line that lets the reader's own `ssh` (and every editor
//! reading `~/.ssh/config`) resolve the app's servers. Written only on a gesture, never rewritten otherwise.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use data::ssh_config::argument;
use gpui::{App, Global};

use crate::fleet::ssh_config;
use crate::runtime::{Runtime, Source};

#[cfg(unix)]
const DIR_MODE: u32 = 0o700;
#[cfg(unix)]
const FILE_MODE: u32 = 0o600;

pub fn include_line(app_config: &Path) -> String {
    format!("Include {}", argument(&app_config.display().to_string()))
}

fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(value)
}

fn includes(line: &str, app_config: &Path) -> bool {
    let trimmed = line.trim();
    let Some((keyword, rest)) = trimmed.split_once(char::is_whitespace) else {
        return false;
    };

    keyword.eq_ignore_ascii_case("include") && unquote(rest.trim()) == app_config.to_string_lossy()
}

pub fn is_shared(content: &str, app_config: &Path) -> bool {
    content.split('\n').any(|line| includes(line, app_config))
}

/// At the top: `ssh` keeps the first value it meets, and below a `Host *` the include would inherit it.
pub fn with_include(content: &str, app_config: &Path) -> String {
    if is_shared(content, app_config) {
        return content.to_owned();
    }

    let rest = if content.is_empty() || content.starts_with('\n') {
        ""
    } else {
        "\n"
    };

    format!("{}\n{rest}{content}", include_line(app_config))
}

/// Removes the line wherever the reader moved it.
pub fn without_include(content: &str, app_config: &Path) -> String {
    let kept = content
        .split('\n')
        .filter(|line| !includes(line, app_config))
        .collect::<Vec<_>>()
        .join("\n");

    match kept.strip_prefix('\n') {
        Some(rest) if !content.starts_with('\n') => rest.to_owned(),
        _ => kept,
    }
}

fn read_or_empty(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

pub fn shared_at(user_config: &Path, app_config: &Path) -> bool {
    is_shared(&read_or_empty(user_config), app_config)
}

/// A new file is created closed; an existing one keeps the modes its owner gave, which ssh already accepts.
pub fn share_at(user_config: &Path, app_config: &Path, shared: bool) -> io::Result<bool> {
    let before = read_or_empty(user_config);
    let after = if shared {
        with_include(&before, app_config)
    } else {
        without_include(&before, app_config)
    };

    if after != before {
        let fresh = !user_config.exists();

        if let Some(folder) = user_config.parent() {
            create_closed(folder)?;
        }

        fs::write(user_config, after)?;

        if fresh {
            close(user_config, FILE_MODE)?;
        }
    }

    Ok(shared_at(user_config, app_config))
}

#[cfg(unix)]
fn create_closed(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;

    fs::DirBuilder::new()
        .recursive(true)
        .mode(DIR_MODE)
        .create(folder)
}

#[cfg(not(unix))]
fn create_closed(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)
}

#[cfg(unix)]
fn close(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn close(_: &Path, _: u32) -> io::Result<()> {
    Ok(())
}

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

impl SshShare for FileShare {
    fn user_config(&self) -> String {
        self.user_config.display().to_string()
    }

    fn shared(&self) -> bool {
        shared_at(&self.user_config, &self.app_config)
    }

    fn share(&self) -> io::Result<()> {
        share_at(&self.user_config, &self.app_config, true).map(drop)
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
    let share: Arc<dyn SshShare> = match (&Runtime::get(cx).source, home) {
        (Source::Own(folder) | Source::Electron(folder), Some(home)) => Arc::new(FileShare {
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

    fn app() -> PathBuf {
        PathBuf::from("/Users/me/Library/Application Support/Pupitre/ssh/config")
    }

    fn bare() -> PathBuf {
        PathBuf::from("/home/me/.config/Pupitre/ssh/config")
    }

    #[test]
    fn the_line_quotes_a_path_with_a_space_and_leaves_a_bare_one_bare() {
        assert_eq!(
            include_line(&app()),
            "Include \"/Users/me/Library/Application Support/Pupitre/ssh/config\""
        );
        assert_eq!(
            include_line(&bare()),
            "Include /home/me/.config/Pupitre/ssh/config"
        );
    }

    #[test]
    fn the_line_is_recognised_quoted_or_bare_whatever_the_keyword_case() {
        let quoted = format!("  include \"{}\"  ", app().display());
        let plain = format!("INCLUDE {}", bare().display());

        assert!(is_shared(&quoted, &app()));
        assert!(is_shared(&plain, &bare()));
        assert!(!is_shared("Include /elsewhere/config", &bare()));
    }

    #[test]
    fn the_line_goes_at_the_top_once() {
        let before = "Host *\n  ServerAliveInterval 30\n";
        let after = with_include(before, &bare());

        assert_eq!(after, format!("{}\n\n{before}", include_line(&bare())));
        assert_eq!(with_include(&after, &bare()), after);
        assert_eq!(
            with_include("", &bare()),
            format!("{}\n", include_line(&bare()))
        );
    }

    #[test]
    fn removing_the_line_gives_back_what_was_there_wherever_it_moved() {
        let before = "Host *\n  ServerAliveInterval 30\n";

        assert_eq!(
            without_include(&with_include(before, &bare()), &bare()),
            before
        );

        let moved = format!("Host a\n  User x\n{}\nHost b\n", include_line(&bare()));

        assert_eq!(
            without_include(&moved, &bare()),
            "Host a\n  User x\nHost b\n"
        );
    }

    #[test]
    fn on_disk_a_missing_file_is_born_closed_and_an_existing_one_keeps_its_modes() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let user = folder.path().join(".ssh").join("config");

        assert!(share_at(&user, &app(), true).unwrap_or_else(|error| panic!("{error}")));
        assert!(shared_at(&user, &app()));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let mode = fs::metadata(&user)
                .map(|meta| meta.permissions().mode() & 0o777)
                .unwrap_or_default();

            assert_eq!(mode, 0o600);
        }

        fs::write(&user, "Host mine\n  User me\n").unwrap_or_else(|error| panic!("{error}"));
        share_at(&user, &app(), true).unwrap_or_else(|error| panic!("{error}"));

        let written = fs::read_to_string(&user).unwrap_or_default();

        assert!(written.ends_with("Host mine\n  User me\n"));
        assert!(!share_at(&user, &app(), false).unwrap_or(true));
        assert_eq!(
            fs::read_to_string(&user).unwrap_or_default(),
            "Host mine\n  User me\n"
        );
    }

    #[test]
    fn removing_from_a_missing_file_writes_nothing() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let user = folder.path().join(".ssh").join("config");

        assert!(!share_at(&user, &app(), false).unwrap_or(true));
        assert!(!user.exists());
    }
}
