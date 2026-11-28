use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::files::{FileModes, set_mode, write_atomically};
use crate::ssh_config::{RenderOptions, SshPaths, SshServer, render_ssh_config};

const DIR_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;
const SHARED_BITS: u32 = 0o077;

fn points_at_root(paths: &SshPaths) -> bool {
    match (fs::canonicalize(&paths.link), fs::canonicalize(&paths.root)) {
        (Ok(link), Ok(root)) => link == root,
        _ => false,
    }
}

/// JetBrains Gateway splits `IdentityFile` on spaces even when quoted, so paths go through a space-free link.
#[cfg(unix)]
pub fn ensure_link(paths: &SshPaths) -> Option<PathBuf> {
    match fs::symlink_metadata(&paths.link) {
        Ok(held) if held.file_type().is_symlink() => {
            if points_at_root(paths) {
                return Some(paths.link.clone());
            }

            // A link pointing elsewhere is the app's own, left by a data folder that moved.
            fs::remove_file(&paths.link).ok()?;
        }
        Ok(_) => return None,
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }

    let parent = paths.link.parent()?;
    fs::create_dir_all(parent).ok()?;
    set_mode(parent, DIR_MODE).ok()?;
    std::os::unix::fs::symlink(&paths.root, &paths.link).ok()?;

    Some(paths.link.clone())
}

#[cfg(not(unix))]
pub fn ensure_link(_paths: &SshPaths) -> Option<PathBuf> {
    None
}

/// A folder squatted by another account is refused: ssh then runs without a master, slower but safe.
#[cfg(unix)]
pub fn ensure_control_dir(dir: &Path, uid: u32) -> bool {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};

    if let Err(failure) = fs::DirBuilder::new().mode(DIR_MODE).create(dir)
        && failure.kind() != io::ErrorKind::AlreadyExists
    {
        return false;
    }

    let Ok(held) = fs::symlink_metadata(dir) else {
        return false;
    };

    if !held.is_dir() || held.uid() != uid {
        return false;
    }

    held.mode() & SHARED_BITS == 0 || set_mode(dir, DIR_MODE).is_ok()
}

pub fn write_ssh_config(
    servers: &[SshServer],
    paths: &SshPaths,
    options: &RenderOptions,
) -> io::Result<()> {
    let modes = FileModes {
        file: Some(FILE_MODE),
        dir: Some(DIR_MODE),
    };

    write_atomically(
        &paths.config_path,
        render_ssh_config(servers, paths, options),
        modes,
    )?;

    if !paths.known_hosts_path.exists() {
        write_atomically(&paths.known_hosts_path, "", modes)?;
    }

    Ok(())
}
