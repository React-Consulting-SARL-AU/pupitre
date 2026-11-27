//! Electron's `main/ssh-share.ts`: one `Include` line in the person's own `~/.ssh/config`, laid or taken away on
//! their gesture only, so `ssh <name>` works from any terminal.

use std::fs;
use std::io;
use std::path::Path;

use data::ssh_config::argument;

const DIR_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;

pub fn include_line(app_config: &str) -> String {
    format!("Include {}", argument(app_config))
}

fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(value)
}

fn includes(line: &str, app_config: &str) -> bool {
    let trimmed = line.trim();
    let Some(keyword) = trimmed
        .get(..7)
        .filter(|word| word.eq_ignore_ascii_case("include"))
    else {
        return false;
    };
    let rest = &trimmed[keyword.len()..];

    rest.starts_with(char::is_whitespace) && unquote(rest.trim()) == app_config
}

pub fn is_shared(content: &str, app_config: &str) -> bool {
    content.split('\n').any(|line| includes(line, app_config))
}

/// At the top: `ssh` keeps the first value it meets, and below a `Host *` the include would inherit it.
pub fn with_include(content: &str, app_config: &str) -> String {
    if is_shared(content, app_config) {
        return content.to_owned();
    }

    let gap = if content.is_empty() || content.starts_with('\n') {
        ""
    } else {
        "\n"
    };

    format!("{}\n{gap}{content}", include_line(app_config))
}

/// Removes the line wherever the reader moved it.
pub fn without_include(content: &str, app_config: &str) -> String {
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

pub fn shared_at(user_config: &Path, app_config: &str) -> bool {
    is_shared(&read_or_empty(user_config), app_config)
}

/// A new file is created closed; an existing one keeps the modes its owner gave, which ssh already accepts.
pub fn share_at(user_config: &Path, app_config: &str, shared: bool) -> io::Result<bool> {
    let before = read_or_empty(user_config);
    let after = if shared {
        with_include(&before, app_config)
    } else {
        without_include(&before, app_config)
    };

    if after != before {
        let fresh = !user_config.exists();

        if let Some(dir) = user_config.parent() {
            fs::create_dir_all(dir)?;
            set_mode(dir, DIR_MODE, fresh)?;
        }

        fs::write(user_config, after)?;
        set_mode(user_config, FILE_MODE, fresh)?;
    }

    Ok(shared_at(user_config, app_config))
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32, fresh: bool) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    if !fresh {
        return Ok(());
    }

    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(_: &Path, _: u32, _: bool) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = "/Users/someone/Library/Application Support/dev.pupitre.app/ssh/config";

    #[test]
    fn the_line_is_quoted_when_the_path_has_a_space() {
        assert_eq!(include_line(APP), format!("Include \"{APP}\""),);
        assert_eq!(include_line("/a/config"), "Include /a/config");
    }

    #[test]
    fn the_line_goes_on_top_once_and_leaves_from_wherever_it_was_moved() {
        let own = "Host *\n  ServerAliveInterval 30\n";
        let shared = with_include(own, APP);

        assert!(shared.starts_with(&include_line(APP)));
        assert_eq!(with_include(&shared, APP), shared);
        assert_eq!(without_include(&shared, APP), own);

        let moved = format!("{own}  include \"{APP}\"\n");

        assert!(is_shared(&moved, APP));
        assert_eq!(without_include(&moved, APP), own);
        assert_eq!(with_include("", APP), format!("{}\n", include_line(APP)));
    }

    #[test]
    fn a_file_is_written_only_on_a_change_and_a_new_one_is_closed() {
        let home = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let config = home.path().join(".ssh").join("config");

        assert!(share_at(&config, APP, true).unwrap_or_else(|error| panic!("{error}")));
        assert!(shared_at(&config, APP));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let mode = fs::metadata(&config)
                .unwrap_or_else(|error| panic!("{error}"))
                .permissions()
                .mode();

            assert_eq!(mode & 0o777, FILE_MODE);
        }

        assert!(!share_at(&config, APP, false).unwrap_or_else(|error| panic!("{error}")));
        assert_eq!(read_or_empty(&config), "");
    }
}
