use std::collections::VecDeque;
use std::fs::File;
use std::io;

use crate::error::Sentinel;
use crate::real::path::{base, clean, dir, is_abs, join, join_path};
use crate::real::root::{Info, Root, errno, stat_fd};
use crate::{Error, Result};

pub(crate) const MAX_LINK_HOPS: u32 = 8;

/// One component at a time, following only links root owns in a folder root holds, so none can be planted or swapped.
pub(crate) fn open_dir(path: &str) -> Result<Root> {
    let mut current = Root::open("/")?;
    let mut reached = "/".to_string();
    let mut pending: VecDeque<String> = components(path).into();
    let mut hops = 0;

    while let Some(name) = pending.pop_front() {
        let failed = |reached: &str, error: io::Error| Error::io("open", &join(&[reached, &name]), error);

        let info = current.lstat(&name).map_err(|error| failed(&reached, unwrapped(error)))?;

        if info.is_link() {
            let target = trusted_target(&current, &name, &info, &mut hops).map_err(|error| failed(&reached, error))?;
            let target = if is_abs(&target) { target } else { join(&[&reached, &target]) };

            for part in components(&target).into_iter().rev() {
                pending.push_front(part);
            }

            reached = "/".to_string();
            current = Root::open("/")?;

            continue;
        }

        current = enter(&current, &name, &info).map_err(|error| failed(&reached, error))?;
        reached = join(&[&reached, &name]);
    }

    Ok(current)
}

fn trusted_target(dir: &Root, name: &str, link: &Info, hops: &mut u32) -> io::Result<String> {
    *hops += 1;
    if *hops > MAX_LINK_HOPS {
        return Err(errno(libc::ELOOP));
    }

    if !held_by_root(dir, link) {
        return Err(Sentinel::UntrustedLink.into());
    }

    dir.readlink(name).map_err(io::Error::from)
}

/// Checks the opened folder is the one Lstat saw: a link swapped in between is refused, never followed.
pub(crate) fn enter(current: &Root, name: &str, seen: &Info) -> io::Result<Root> {
    if !seen.is_dir() {
        return Err(errno(libc::ENOTDIR));
    }

    let next = current.open_root(name).map_err(unwrapped)?;

    match next.stat(".") {
        Ok(opened) if seen.same(&opened) => Ok(next),
        _ => Err(Sentinel::Changed.into()),
    }
}

/// Root owns the link and its folder, which others cannot write, or only in their own entries (sticky).
fn held_by_root(dir: &Root, link: &Info) -> bool {
    if link.uid != 0 {
        return false;
    }

    let Ok(folder) = dir.stat(".") else {
        return false;
    };

    folder.uid == 0 && (folder.perm() & 0o022 == 0 || folder.sticky())
}

pub(crate) fn components(path: &str) -> Vec<String> {
    let mut path = path.to_string();

    if !is_abs(&path)
        && let Ok(cwd) = std::env::current_dir()
    {
        path = join(&[&cwd.to_string_lossy(), &path]);
    }

    clean(&path).split('/').filter(|part| !part.is_empty()).map(String::from).collect()
}

/// The *PathError's own cause, as Go's unwrapped keeps it.
fn unwrapped(error: Error) -> io::Error {
    match error {
        Error::Io { source, .. } => source,
        other => other.into(),
    }
}

pub(crate) fn open_parent(path: &str) -> Result<(Root, String)> {
    let name = base(path);
    if name == "/" || name == "." || name == ".." {
        return Err(Error::io("open", path, errno(libc::EINVAL)));
    }

    Ok((open_dir(&dir(path))?, name))
}

/// Never a link at name, nor a pipe swapped in, which would block the open.
pub(crate) fn open_entry(dir: &Root, name: &str, flags: libc::c_int) -> Result<(File, Info)> {
    let seen = dir.lstat(name)?;
    regular(name, &seen)?;

    let handle = dir.open_file(name, flags | libc::O_NONBLOCK, 0)?;

    match stat_fd(&handle) {
        Ok(opened) if seen.same(&opened) => Ok((handle, opened)),
        _ => Err(Error::io("open", name, Sentinel::Changed.into())),
    }
}

fn regular(name: &str, info: &Info) -> Result<()> {
    if info.is_link() {
        return Err(Error::io("open", name, errno(libc::ELOOP)));
    }

    if !info.is_regular() {
        return Err(Error::io("open", name, errno(libc::EINVAL)));
    }

    Ok(())
}

/// The file and the name Go gives it, which its read errors carry.
pub(crate) fn open_regular(path: &str) -> Result<(File, String)> {
    let (dir, name) = open_parent(path)?;
    let (handle, _) = open_entry(&dir, &name, libc::O_RDONLY)?;

    Ok((handle, join_path(dir.name(), &name)))
}
