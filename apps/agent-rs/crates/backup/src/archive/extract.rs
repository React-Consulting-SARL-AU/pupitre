use std::ffi::CString;
use std::io::{self, Read};
use std::mem::MaybeUninit;

use sys::root::Root;
use time::OffsetDateTime;

use super::{ArchiveError, clean, clean_name, dir, join, within};

/// A chain of links longer than the kernel's own limit is a loop.
const MAX_LINK_HOPS: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    pub uid: i32,
    pub gid: i32,
}

pub const UNCHANGED: Owner = Owner { uid: -1, gid: -1 };

/// user.Lookup: the account's numeric owner, from the passwd database.
pub fn lookup(name: &str) -> Result<Owner, ArchiveError> {
    let unknown = || ArchiveError::Io(io::Error::new(io::ErrorKind::NotFound, format!("user: unknown user {name}")));
    let cname = CString::new(name).map_err(|_| unknown())?;
    let mut size = 1024;

    loop {
        let mut entry = MaybeUninit::<libc::passwd>::uninit();
        let mut buffer = vec![0 as libc::c_char; size];
        let mut found: *mut libc::passwd = std::ptr::null_mut();

        // SAFETY: getpwnam_r writes only into the entry and buffer it is handed, and found points into them on success.
        let code = unsafe { libc::getpwnam_r(cname.as_ptr(), entry.as_mut_ptr(), buffer.as_mut_ptr(), size, &mut found) };
        if code == libc::ERANGE {
            size *= 2;
            continue;
        }

        if code != 0 || found.is_null() {
            return Err(unknown());
        }

        // SAFETY: the call succeeded and found is not null, so the entry is filled.
        let entry = unsafe { entry.assume_init() };

        return Ok(Owner { uid: entry.pw_uid as i32, gid: entry.pw_gid as i32 });
    }
}

struct Folder {
    name: String,
    mode: u32,
    modified: OffsetDateTime,
}

/// Everything goes through the root: neither a climbing name nor a link planted in the tree can put a byte outside it.
pub fn extract(input: impl Read, root: &str, owner: Owner) -> Result<(), ArchiveError> {
    let scoped = Root::open(root)?;

    unpack(input, &scoped, root, owner)
}

/// `rel` is reached through `base`, so a link swapped in for it can only lead somewhere else under `base`.
pub fn extract_in(input: impl Read, base: &Root, rel: &str, owner: Owner) -> Result<(), ArchiveError> {
    let scoped = base.open_root(rel)?;

    unpack(input, &scoped, &join(&[base.name(), rel]), owner)
}

fn unpack(input: impl Read, scoped: &Root, root: &str, owner: Owner) -> Result<(), ArchiveError> {
    let mut archive = ::tar::Archive::new(input);
    let mut folders = Vec::new();
    let mut links = Vec::new();

    for entry in archive.entries()? {
        let mut entry = entry?;

        let raw = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let name = clean_name(&raw).ok_or_else(|| ArchiveError::Unsafe { name: raw.clone() })?;

        let header = entry.header();
        let mode = header.mode()? & 0o777;
        let modified = OffsetDateTime::from_unix_timestamp(header.mtime()? as i64).unwrap_or(OffsetDateTime::UNIX_EPOCH);

        match header.entry_type() {
            ::tar::EntryType::Directory => {
                ensure_dir(scoped, &name, owner)?;
                folders.push(Folder { name, mode, modified });
            }
            ::tar::EntryType::Regular => write_entry(scoped, &name, mode, modified, &mut entry, owner)?,
            ::tar::EntryType::Symlink => {
                let target = entry.link_name_bytes().map(|target| String::from_utf8_lossy(&target).into_owned()).unwrap_or_default();
                if !super::inside(root, &name, &target) {
                    return Err(ArchiveError::Unsafe { name: raw });
                }

                link_entry(scoped, &name, &target, owner)?;
                links.push(name);
            }
            _ => {}
        }
    }

    keep_inside(scoped, root, &links)?;

    // Folder modes and dates go last: a read-only folder would refuse its own files, and each file written bumps the date.
    for folder in folders.iter().rev() {
        scoped.chmod(&folder.name, folder.mode)?;
        scoped.chtimes(&folder.name, Some(folder.modified), Some(folder.modified))?;
    }

    Ok(())
}

/// inside reads each link alone, yet a chain of inside-looking links can lead out: each is followed to its end on disk.
fn keep_inside(scoped: &Root, root: &str, links: &[String]) -> Result<(), ArchiveError> {
    let real_root = resolve_on_disk(root)?;

    let escaping: Vec<&String> =
        links.iter().filter(|name| resolve_on_disk(&join(&[root, name])).map_or(true, |end| !within(&real_root, &end))).collect();

    for name in &escaping {
        match scoped.remove(name) {
            Err(error) if !error.is_not_exist() => return Err(error.into()),
            _ => {}
        }
    }

    match escaping.first() {
        Some(name) => Err(ArchiveError::Unsafe { name: name.to_string() }),
        None => Ok(()),
    }
}

/// One component at a time, as the kernel does; what does not exist yet is taken as written.
fn resolve_on_disk(full: &str) -> Result<String, ArchiveError> {
    let mut current = "/".to_string();
    let mut pending: Vec<String> = clean(full).split('/').rev().map(str::to_string).collect();
    let mut hops = 0;

    while let Some(part) = pending.pop() {
        match part.as_str() {
            "" | "." => continue,
            ".." => {
                current = dir(&current);

                continue;
            }
            _ => {}
        }

        let next = join(&[&current, &part]);

        let linked = std::fs::symlink_metadata(&next).is_ok_and(|info| info.file_type().is_symlink());
        if !linked {
            current = next;

            continue;
        }

        hops += 1;
        if hops > MAX_LINK_HOPS {
            return Err(ArchiveError::Unsafe { name: full.to_string() });
        }

        let target = std::fs::read_link(&next)?.to_string_lossy().into_owned();
        if target.starts_with('/') {
            current = "/".into();
        }

        pending.extend(target.split('/').rev().map(str::to_string));
    }

    Ok(current)
}

/// Written beside its place then renamed over it: a running binary refuses writes, and a rename leaves it its old inode.
fn write_entry(
    scoped: &Root,
    name: &str,
    mode: u32,
    modified: OffsetDateTime,
    content: &mut dyn Read,
    owner: Owner,
) -> Result<(), ArchiveError> {
    ensure_dir(scoped, &dir(name), owner)?;
    clear_way(scoped, name)?;

    let staged = join(&[&dir(name), &format!(".{}.restoring-{}", super::base(name), random_text()?)]);

    let laid = stage_entry(scoped, &staged, mode, modified, content, owner).and_then(|()| Ok(scoped.rename(&staged, name)?));
    if laid.is_err() {
        let _ = scoped.remove(&staged);
    }

    laid
}

fn stage_entry(
    scoped: &Root,
    name: &str,
    mode: u32,
    modified: OffsetDateTime,
    content: &mut dyn Read,
    owner: Owner,
) -> Result<(), ArchiveError> {
    let mut file = scoped.open_file(name, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL, 0o600)?;
    io::copy(content, &mut file)?;
    drop(file);

    scoped.chmod(name, mode)?;
    chown(scoped, name, owner)?;

    Ok(scoped.chtimes(name, Some(modified), Some(modified))?)
}

fn link_entry(scoped: &Root, name: &str, target: &str, owner: Owner) -> Result<(), ArchiveError> {
    ensure_dir(scoped, &dir(name), owner)?;
    clear_way(scoped, name)?;
    scoped.symlink(target, name)?;

    chown(scoped, name, owner)
}

/// A link is never written through, and a folder never overwritten by a file.
fn clear_way(scoped: &Root, name: &str) -> Result<(), ArchiveError> {
    match scoped.lstat(name) {
        Err(error) if error.is_not_exist() => Ok(()),
        Err(error) => Err(error.into()),
        Ok(info) if info.is_regular() => Ok(()),
        Ok(_) => Ok(scoped.remove_all(name)?),
    }
}

fn ensure_dir(scoped: &Root, name: &str, owner: Owner) -> Result<(), ArchiveError> {
    let mut missing = Vec::new();
    let mut current = name.to_string();

    while current != "." && current != "/" {
        match scoped.lstat(&current) {
            Ok(info) => {
                if !info.is_dir() {
                    scoped.remove(&current)?;
                    missing.push(current);
                }

                break;
            }
            Err(_) => {
                let parent = dir(&current);
                missing.push(current);
                current = parent;
            }
        }
    }

    for folder in missing.iter().rev() {
        match scoped.mkdir(folder, 0o755) {
            Err(error) if error.errno() != Some(libc::EEXIST) => return Err(error.into()),
            _ => {}
        }

        chown(scoped, folder, owner)?;
    }

    Ok(())
}

fn chown(scoped: &Root, name: &str, owner: Owner) -> Result<(), ArchiveError> {
    if owner == UNCHANGED {
        return Ok(());
    }

    Ok(scoped.lchown(name, owner.uid, owner.gid)?)
}

pub fn make_dirs(base: &Root, folder: &str, owner: Owner) -> Result<(), ArchiveError> {
    let name = clean_name(folder).ok_or_else(|| ArchiveError::Unsafe { name: folder.to_string() })?;

    ensure_dir(base, &name, owner)
}

/// Made beside what it will replace, so the later swap stays on one file system.
pub fn staging(base: &Root, parent: &str, label: &str, owner: Owner) -> Result<String, ArchiveError> {
    let mut suffix = [0; 4];
    getrandom::fill(&mut suffix).map_err(io::Error::other)?;

    let staged = join(&[parent, &format!(".pupitre-restore-{label}-{}", super::hex(&suffix))]);
    base.mkdir(&staged, 0o700)?;

    if owner != UNCHANGED
        && let Err(error) = base.lchown(&staged, owner.uid, owner.gid)
    {
        let _ = base.remove_all(&staged);

        return Err(error.into());
    }

    Ok(staged)
}

/// Steps go through base so links stay under it; the archive's date is restored, else a moved folder is resent next backup.
pub fn swap(base: &Root, staged: &str, target: &str) -> Result<(), ArchiveError> {
    let info = base.lstat(staged)?;
    let mut aside = None;

    if base.lstat(target).is_ok() {
        let replaced = format!("{target}.pupitre-replaced");
        base.remove_all(&replaced)?;
        base.rename(target, &replaced)?;
        aside = Some(replaced);
    }

    if let Err(error) = base.rename(staged, target) {
        if let Some(replaced) = &aside {
            let _ = base.rename(replaced, target);
        }

        return Err(error.into());
    }

    if let Some(replaced) = &aside {
        base.remove_all(replaced)?;
    }

    if info.is_link() {
        return Ok(());
    }

    Ok(base.chtimes(target, Some(info.mtime), Some(info.mtime))?)
}

/// rand.Text's alphabet, eight of its characters.
fn random_text() -> Result<String, ArchiveError> {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

    let mut drawn = [0; 8];
    getrandom::fill(&mut drawn).map_err(io::Error::other)?;

    Ok(drawn.iter().map(|byte| ALPHABET[usize::from(byte % 32)] as char).collect())
}

#[cfg(test)]
mod tests;
