use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::files::{set_mode, suffixed};

const DEFAULT_PORT: u32 = 22;
const DIR_MODE: u32 = 0o700;
const PRIVATE_MODE: u32 = 0o600;
const PUBLIC_MODE: u32 = 0o644;
const SERVER_ID_MAX: usize = 64;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum KeyError {
    #[error("refusal.key.name")]
    Name { server_id: String },
    #[error("refusal.key.generate")]
    Generate,
    #[error("refusal.key.unreadable")]
    Unreadable,
    #[error("refusal.key.missing")]
    Missing { path: PathBuf },
    #[error("refusal.key.public")]
    Public,
    #[error("{0}")]
    Io(String),
}

impl From<io::Error> for KeyError {
    fn from(failure: io::Error) -> Self {
        Self::Io(failure.to_string())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeyPaths {
    pub key_path: PathBuf,
    pub public_key_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeyPair {
    pub paths: KeyPaths,
    pub public_key: String,
}

fn is_server_id(id: &str) -> bool {
    let bytes = id.as_bytes();

    !bytes.is_empty()
        && bytes.len() <= SERVER_ID_MAX
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'-')
}

pub fn key_paths(dir: &Path, server_id: &str) -> Result<KeyPaths, KeyError> {
    if !is_server_id(server_id) {
        return Err(KeyError::Name {
            server_id: server_id.to_owned(),
        });
    }

    let key_path = dir.join(server_id);

    Ok(KeyPaths {
        public_key_path: suffixed(&key_path, ".pub"),
        key_path,
    })
}

fn ensure_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;

    set_mode(dir, DIR_MODE)
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(failure) if failure.kind() != io::ErrorKind::NotFound => Err(failure),
        _ => Ok(()),
    }
}

fn seal(paths: KeyPaths) -> Result<KeyPair, KeyError> {
    set_mode(&paths.key_path, PRIVATE_MODE)?;
    set_mode(&paths.public_key_path, PUBLIC_MODE)?;

    let public_key = fs::read_to_string(&paths.public_key_path)?
        .trim()
        .to_owned();

    Ok(KeyPair { paths, public_key })
}

/// Blocking: callers run it off the UI thread.
pub fn generate_key(dir: &Path, server_id: &str) -> Result<KeyPair, KeyError> {
    let paths = key_paths(dir, server_id)?;

    ensure_dir(dir)?;
    remove_if_present(&paths.key_path)?;
    remove_if_present(&paths.public_key_path)?;

    let made = Command::new("ssh-keygen")
        .args(["-t", "ed25519", "-N", "", "-q", "-C"])
        .arg(format!("pupitre {server_id}"))
        .arg("-f")
        .arg(&paths.key_path)
        .output()
        .map_err(|_| KeyError::Generate)?;

    if !made.status.success() {
        return Err(KeyError::Generate);
    }

    seal(paths)
}

/// Drops the comment: an imported key's comment names another machine's hostname.
fn public_half(key_path: &Path) -> Result<String, KeyError> {
    let read = Command::new("ssh-keygen")
        .arg("-y")
        .arg("-f")
        .arg(key_path)
        .output()
        .map_err(|_| KeyError::Unreadable)?;

    if !read.status.success() {
        return Err(KeyError::Unreadable);
    }

    let text = String::from_utf8_lossy(&read.stdout);

    Ok(text
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" "))
}

/// Copied rather than referenced: a file the app does not own could vanish in someone else's cleanup.
pub fn import_key(dir: &Path, server_id: &str, source: &Path) -> Result<KeyPair, KeyError> {
    let paths = key_paths(dir, server_id)?;

    let text = match fs::read(source) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => {
            return Err(KeyError::Missing {
                path: source.to_path_buf(),
            });
        }
        Err(failure) => return Err(failure.into()),
    };

    if !text.contains("PRIVATE KEY") {
        return Err(KeyError::Public);
    }

    ensure_dir(dir)?;
    fs::copy(source, &paths.key_path)?;
    set_mode(&paths.key_path, PRIVATE_MODE)?;

    let derived = public_half(&paths.key_path)?;
    fs::write(&paths.public_key_path, format!("{derived}\n"))?;

    seal(paths)
}

pub fn read_public_key(dir: &Path, server_id: &str) -> Option<String> {
    let paths = key_paths(dir, server_id).ok()?;

    fs::read_to_string(paths.public_key_path)
        .ok()
        .map(|text| text.trim().to_owned())
}

pub fn remove_key(dir: &Path, server_id: &str) -> io::Result<()> {
    let Ok(paths) = key_paths(dir, server_id) else {
        return Ok(());
    };

    remove_if_present(&paths.key_path)?;
    remove_if_present(&paths.public_key_path)
}

/// The app folder on macOS is `~/Library/Application Support/…`, whose space a shell would split.
fn shell_argument(value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));

    if plain {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

pub fn copy_id_command(user: &str, host: &str, port: u32, public_key_path: &Path) -> String {
    let mut parts = vec![
        "ssh-copy-id".to_owned(),
        "-i".to_owned(),
        shell_argument(&public_key_path.to_string_lossy()),
    ];

    if port != DEFAULT_PORT {
        parts.push("-p".to_owned());
        parts.push(port.to_string());
    }

    parts.push(shell_argument(&format!("{user}@{host}")));

    parts.join(" ")
}
