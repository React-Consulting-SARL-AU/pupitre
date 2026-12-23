use std::ffi::{CStr, CString};
use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};

use time::OffsetDateTime;

use super::path::{join_path, valid};
use crate::error::Sentinel;
use crate::{Error, Result};

const MAX_SYMLINKS: u32 = 8;
const MAX_STEPS: u32 = 255;
const MAX_RESTARTS: u32 = 8;
const READ_BATCH: usize = 1024;

const NO_HANDLE_TERMINAL_SLASH: u32 = 1;
const CREATING_DIRECTORY: u32 = 2;

/// Go leaves a trailing slash to mkdirat itself on Linux only.
#[cfg(target_os = "linux")]
const MKDIR_FLAGS: u32 = CREATING_DIRECTORY | NO_HANDLE_TERMINAL_SLASH;
#[cfg(not(target_os = "linux"))]
const MKDIR_FLAGS: u32 = CREATING_DIRECTORY;

/// What a stat reports, the way fs.FileInfo and syscall.Stat_t expose it.
#[derive(Clone, Copy, Debug)]
pub struct Info {
    pub mode: u32,
    pub size: i64,
    pub mtime: OffsetDateTime,
    pub uid: u32,
    pub gid: u32,
    dev: u64,
    ino: u64,
}

impl Info {
    #[allow(clippy::unnecessary_cast)]
    fn of(stat: &libc::stat) -> Info {
        let nanos = i128::from(stat.st_mtime) * 1_000_000_000 + i128::from(stat.st_mtime_nsec);

        Info {
            mode: stat.st_mode as u32,
            size: stat.st_size,
            mtime: OffsetDateTime::from_unix_timestamp_nanos(nanos).unwrap_or(OffsetDateTime::UNIX_EPOCH),
            uid: stat.st_uid,
            gid: stat.st_gid,
            dev: stat.st_dev as u64,
            ino: stat.st_ino as u64,
        }
    }

    #[allow(clippy::unnecessary_cast)]
    fn kind(&self) -> u32 {
        self.mode & libc::S_IFMT as u32
    }

    #[allow(clippy::unnecessary_cast)]
    pub fn is_dir(&self) -> bool {
        self.kind() == libc::S_IFDIR as u32
    }

    #[allow(clippy::unnecessary_cast)]
    pub fn is_link(&self) -> bool {
        self.kind() == libc::S_IFLNK as u32
    }

    #[allow(clippy::unnecessary_cast)]
    pub fn is_regular(&self) -> bool {
        self.kind() == libc::S_IFREG as u32
    }

    /// FileMode.Perm().
    pub fn perm(&self) -> u32 {
        self.mode & 0o777
    }

    #[allow(clippy::unnecessary_cast)]
    pub(crate) fn sticky(&self) -> bool {
        self.mode & libc::S_ISVTX as u32 != 0
    }

    /// os.SameFile.
    pub(crate) fn same(&self, other: &Info) -> bool {
        self.dev == other.dev && self.ino == other.ino
    }
}

pub(crate) fn errno(code: i32) -> io::Error {
    io::Error::from_raw_os_error(code)
}

pub(crate) fn is_errno(error: &io::Error, code: i32) -> bool {
    error.raw_os_error() == Some(code)
}

fn is_not_exist(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

/// syscall.BytePtrFromString refuses a NUL the same way.
pub(crate) fn c_name(name: &str) -> io::Result<CString> {
    CString::new(name).map_err(|_| errno(libc::EINVAL))
}

fn retry(mut call: impl FnMut() -> libc::c_int) -> io::Result<libc::c_int> {
    loop {
        let result = call();
        if result >= 0 {
            return Ok(result);
        }

        let error = io::Error::last_os_error();
        if !is_errno(&error, libc::EINTR) {
            return Err(error);
        }
    }
}

pub(crate) fn open_at(dir: RawFd, name: &str, flags: libc::c_int, perm: u32) -> io::Result<OwnedFd> {
    let name = c_name(name)?;
    let fd = retry(|| unsafe { libc::openat(dir, name.as_ptr(), flags | libc::O_CLOEXEC, perm as libc::c_uint) })?;

    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

pub(crate) fn stat_at(dir: RawFd, name: &str, flags: libc::c_int) -> io::Result<Info> {
    let name = c_name(name)?;
    let mut stat = MaybeUninit::<libc::stat>::uninit();
    retry(|| unsafe { libc::fstatat(dir, name.as_ptr(), stat.as_mut_ptr(), flags) })?;

    Ok(Info::of(unsafe { stat.assume_init_ref() }))
}

pub(crate) fn stat_fd(fd: &impl AsRawFd) -> io::Result<Info> {
    let mut stat = MaybeUninit::<libc::stat>::uninit();
    retry(|| unsafe { libc::fstat(fd.as_raw_fd(), stat.as_mut_ptr()) })?;

    Ok(Info::of(unsafe { stat.assume_init_ref() }))
}

fn lstat_at(dir: RawFd, name: &str) -> io::Result<Info> {
    stat_at(dir, name, libc::AT_SYMLINK_NOFOLLOW)
}

fn readlink_at(dir: RawFd, name: &str) -> io::Result<String> {
    let cname = c_name(name)?;
    let mut size = 128;

    loop {
        let mut buffer = vec![0u8; size];
        let read = unsafe { libc::readlinkat(dir, cname.as_ptr(), buffer.as_mut_ptr().cast(), size) };

        if read < 0 {
            let error = io::Error::last_os_error();
            if is_errno(&error, libc::EINTR) || is_errno(&error, libc::ERANGE) {
                continue;
            }

            return Err(error);
        }

        let read = read as usize;
        if read < size {
            buffer.truncate(read);

            return Ok(String::from_utf8_lossy(&buffer).into_owned());
        }

        size *= 2;
    }
}

fn mkdir_at(dir: RawFd, name: &str, perm: u32) -> io::Result<()> {
    let name = c_name(name)?;
    retry(|| unsafe { libc::mkdirat(dir, name.as_ptr(), perm as libc::mode_t) })?;

    Ok(())
}

fn unlink_at(dir: RawFd, name: &str, flags: libc::c_int) -> io::Result<()> {
    let name = c_name(name)?;
    retry(|| unsafe { libc::unlinkat(dir, name.as_ptr(), flags) })?;

    Ok(())
}

fn is_no_follow(error: &io::Error) -> bool {
    is_errno(error, libc::ELOOP) || is_errno(error, libc::EMLINK)
}

/// A fault met on the way: a link to follow, or an error, a path error included whose path the walk rewrites.
enum Fault {
    Os(io::Error),
    Symlink(String),
    Path(&'static str, io::Error),
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Fault {
        Fault::Os(error)
    }
}

/// What a walk failed on, before the operation names it.
enum Walk {
    Os(io::Error),
    Path { op: &'static str, path: String, source: io::Error },
}

impl Walk {
    fn at(self, op: &str, name: &str) -> Error {
        match self {
            Walk::Os(source) => Error::io(op, name, source),
            Walk::Path { op: inner, path, source } => Error::io(op, name, Error::io(inner, &path, source).into()),
        }
    }

    fn into_fault(self) -> Fault {
        match self {
            Walk::Os(source) => Fault::Os(source),
            Walk::Path { op, source, .. } => Fault::Path(op, source),
        }
    }
}

fn check_symlink(parent: RawFd, name: &str, original: io::Error) -> Fault {
    match readlink_at(parent, name) {
        Ok(link) => Fault::Symlink(link),
        Err(_) => Fault::Os(original),
    }
}

/// afterResolvingSymlink: a link at the last component is followed by the walk, so f only ever acts on its target.
fn after_resolving_symlink(
    parent: RawFd,
    name: &str,
    mut call: impl FnMut(*const libc::c_char) -> libc::c_int,
) -> std::result::Result<(), Fault> {
    if let Ok(link) = readlink_at(parent, name) {
        return Err(Fault::Symlink(link));
    }

    let name = c_name(name)?;
    retry(|| call(name.as_ptr()))?;

    Ok(())
}

/// chtimesUtimes: Go's zero time, None here, leaves that time as it is.
fn timespec(at: Option<OffsetDateTime>) -> libc::timespec {
    let mut spec: libc::timespec = unsafe { std::mem::zeroed() };

    match at {
        None => spec.tv_nsec = libc::UTIME_OMIT,
        Some(at) => {
            let nanos = at.unix_timestamp_nanos();
            spec.tv_sec = nanos.div_euclid(1_000_000_000) as _;
            spec.tv_nsec = nanos.rem_euclid(1_000_000_000) as _;
        }
    }

    spec
}

/// How a walk enters each folder before the last component.
type OpenDir = dyn Fn(RawFd, &str) -> std::result::Result<OwnedFd, Fault>;

fn open_dir_at(parent: RawFd, name: &str) -> std::result::Result<OwnedFd, Fault> {
    match open_at(parent, name, libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_DIRECTORY, 0) {
        Ok(fd) => Ok(fd),
        Err(error) if is_no_follow(&error) || is_errno(&error, libc::ENOTDIR) => Err(check_symlink(parent, name, error)),
        Err(error) if is_errno(&error, libc::ENOTSUP) || is_errno(&error, libc::EOPNOTSUPP) => Err(Fault::Os(errno(libc::ENOTDIR))),
        Err(error) => Err(Fault::Os(error)),
    }
}

/// splitPathInRoot: a link's target is spliced between the parts already walked and those still ahead.
fn split(path: &str, prefix: &[String], suffix: &[String]) -> io::Result<(Vec<String>, bool)> {
    if path.is_empty() {
        return Err(Sentinel::EmptyPath.into());
    }

    if path.starts_with('/') {
        return Err(Sentinel::PathEscapes.into());
    }

    let bytes = path.as_bytes();
    let mut parts = prefix.to_vec();
    let (mut start, mut end) = (0, 1);

    let ends_in_slash = loop {
        if end < bytes.len() && bytes[end] != b'/' {
            end += 1;
            continue;
        }

        parts.push(path[start..end].to_string());
        let part_end = end;

        while end < bytes.len() && bytes[end] == b'/' {
            end += 1;
        }

        if end == bytes.len() {
            break part_end < bytes.len();
        }

        if parts.last().is_some_and(|last| last == ".") {
            parts.pop();
        }

        start = end;
    };

    if !suffix.is_empty() && parts.last().is_some_and(|last| last == ".") {
        parts.pop();
    }

    parts.extend_from_slice(suffix);

    Ok((parts, ends_in_slash))
}

/// Readdir on a descriptor, in the directory's own order.
pub(crate) struct Listing {
    dir: *mut libc::DIR,
}

#[cfg(target_os = "linux")]
fn errno_slot() -> *mut libc::c_int {
    unsafe { libc::__errno_location() }
}

#[cfg(not(target_os = "linux"))]
fn errno_slot() -> *mut libc::c_int {
    unsafe { libc::__error() }
}

impl Listing {
    pub(crate) fn of(fd: OwnedFd) -> io::Result<Listing> {
        let dir = unsafe { libc::fdopendir(fd.as_raw_fd()) };
        if dir.is_null() {
            return Err(io::Error::last_os_error());
        }

        let _ = fd.into_raw_fd();

        Ok(Listing { dir })
    }

    pub(crate) fn fd(&self) -> RawFd {
        unsafe { libc::dirfd(self.dir) }
    }

    /// Up to max names with their d_type, "." and ".." left out; fewer than max means the end was reached.
    pub(crate) fn next(&mut self, max: usize) -> io::Result<Vec<(String, u8)>> {
        let mut names = Vec::new();

        while names.len() < max {
            unsafe { *errno_slot() = 0 };

            let entry = unsafe { libc::readdir(self.dir) };
            if entry.is_null() {
                let error = io::Error::last_os_error();
                if error.raw_os_error().unwrap_or(0) != 0 {
                    return Err(error);
                }

                break;
            }

            let (name, kind) = unsafe { (CStr::from_ptr((*entry).d_name.as_ptr()), (*entry).d_type) };
            if name.to_bytes() == b"." || name.to_bytes() == b".." {
                continue;
            }

            names.push((name.to_string_lossy().into_owned(), kind));
        }

        Ok(names)
    }
}

impl Drop for Listing {
    fn drop(&mut self) {
        unsafe { libc::closedir(self.dir) };
    }
}

/// os.Root: every name resolved one component at a time under the opened folder, links followed only while they stay inside.
pub struct Root {
    fd: OwnedFd,
    name: String,
}

impl Root {
    pub fn open(name: &str) -> Result<Root> {
        let fd = open_at(libc::AT_FDCWD, name, libc::O_RDONLY, 0).map_err(|error| Error::io("open", name, error))?;

        Root::new(fd, name.to_string())
    }

    fn new(fd: OwnedFd, name: String) -> Result<Root> {
        if stat_fd(&fd).is_ok_and(|info| !info.is_dir()) {
            return Err(Error::io("open", &name, Sentinel::NotADirectory.into()));
        }

        Ok(Root { fd, name })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// doInRoot: f runs on the last component, in the folder every earlier one led to.
    fn walk<T>(
        &self,
        name: &str,
        flags: u32,
        open_dir: Option<&OpenDir>,
        mut f: impl FnMut(RawFd, &str, bool) -> std::result::Result<T, Fault>,
    ) -> std::result::Result<T, Walk> {
        let (mut parts, mut ends_in_slash) = split(name, &[], &[]).map_err(Walk::Os)?;
        let open_dir = open_dir.unwrap_or(&open_dir_at);
        let root = self.fd.as_raw_fd();

        let mut dir: Option<OwnedFd> = None;
        let (mut at, mut steps, mut restarts, mut symlinks) = (0usize, 0u32, 0u32, 0u32);

        loop {
            steps += 1;
            if steps > MAX_STEPS && restarts > MAX_RESTARTS {
                return Err(Walk::Os(errno(libc::ENAMETOOLONG)));
            }

            if parts[at] == ".." {
                restarts += 1;

                let mut end = at + 1;
                while end < parts.len() && parts[end] == ".." {
                    end += 1;
                }

                let count = end - at;
                if count > at {
                    return Err(Walk::Os(Sentinel::PathEscapes.into()));
                }

                parts.drain(at - count..end);
                if parts.is_empty() {
                    parts.push(".".to_string());
                }

                at = 0;
                dir = None;

                continue;
            }

            let current = dir.as_ref().map_or(root, AsRawFd::as_raw_fd);
            let last = at == parts.len() - 1;

            let fault = if last {
                let mut fault = None;

                if ends_in_slash && flags & NO_HANDLE_TERMINAL_SLASH == 0 {
                    match lstat_at(current, &parts[at]) {
                        Err(error) if is_not_exist(&error) && flags & CREATING_DIRECTORY != 0 => {}
                        Err(error) => return Err(Walk::Os(error)),
                        Ok(info) if info.is_dir() => {}
                        Ok(info) if info.is_link() => fault = Some(check_symlink(current, &parts[at], errno(libc::ENOTDIR))),
                        Ok(_) => return Err(Walk::Os(errno(libc::ENOTDIR))),
                    }
                }

                if fault.is_none() {
                    match f(current, &parts[at], ends_in_slash) {
                        Ok(value) => return Ok(value),
                        Err(error) => fault = Some(error),
                    }
                }

                fault
            } else {
                match open_dir(current, &parts[at]) {
                    Ok(fd) => {
                        dir = Some(fd);
                        None
                    }
                    Err(fault) => Some(fault),
                }
            };

            match fault {
                None => {}
                Some(Fault::Symlink(link)) => {
                    symlinks += 1;
                    if symlinks > MAX_SYMLINKS {
                        return Err(Walk::Os(errno(libc::ELOOP)));
                    }

                    let (spliced, slash) = split(&link, &parts[..at], &parts[at + 1..]).map_err(Walk::Os)?;
                    if last && slash {
                        ends_in_slash = true;
                    }

                    if spliced.len() < at || spliced[..at] != parts[..at] {
                        at = 0;
                        dir = None;
                    }

                    parts = spliced;

                    continue;
                }
                Some(Fault::Path(op, source)) => return Err(Walk::Path { op, path: parts[..=at].join("/"), source }),
                Some(Fault::Os(error)) => return Err(Walk::Os(error)),
            }

            at += 1;
        }
    }

    pub fn open_root(&self, name: &str) -> Result<Root> {
        let fd = self
            .walk(name, 0, None, |parent, name, _| match open_at(parent, name, libc::O_RDONLY | libc::O_NOFOLLOW, 0) {
                Ok(fd) => Ok(fd),
                Err(error) if is_no_follow(&error) => Err(check_symlink(parent, name, error)),
                Err(error) => Err(Fault::Os(error)),
            })
            .map_err(|walk| walk.at("openat", name))?;

        Root::new(fd, join_path(&self.name, name))
    }

    /// flags are open(2)'s, as os.O_* are.
    pub fn open_file(&self, name: &str, flags: libc::c_int, perm: u32) -> Result<File> {
        let exclusive = flags & (libc::O_CREAT | libc::O_EXCL) == libc::O_CREAT | libc::O_EXCL;

        let fd = self
            .walk(name, 0, None, |parent, name, _| match open_at(parent, name, flags | libc::O_NOFOLLOW, perm) {
                Ok(fd) => Ok(fd),
                Err(error) if !exclusive && (is_no_follow(&error) || is_errno(&error, libc::ENOTDIR)) => {
                    Err(check_symlink(parent, name, error))
                }
                Err(error) if exclusive && is_errno(&error, libc::ELOOP) => Err(Fault::Os(errno(libc::EEXIST))),
                Err(error) => Err(Fault::Os(error)),
            })
            .map_err(|walk| walk.at("openat", name))?;

        Ok(File::from(fd))
    }

    pub fn stat(&self, name: &str) -> Result<Info> {
        self.describe(name, false)
    }

    pub fn lstat(&self, name: &str) -> Result<Info> {
        self.describe(name, true)
    }

    fn describe(&self, name: &str, lstat: bool) -> Result<Info> {
        self.walk(name, 0, None, |parent, name, _| {
            let info = lstat_at(parent, name)?;
            if !lstat && info.is_link() {
                return Err(check_symlink(parent, name, errno(libc::ELOOP)));
            }

            Ok(info)
        })
        .map_err(|walk| walk.at("statat", name))
    }

    pub fn readlink(&self, name: &str) -> Result<String> {
        self.walk(name, 0, None, |parent, name, _| Ok(readlink_at(parent, name)?)).map_err(|walk| walk.at("readlinkat", name))
    }

    /// Like Go's, the target is not checked: a link may name anything, the root only refuses to follow it out.
    pub fn symlink(&self, target: &str, name: &str) -> Result<()> {
        self.walk(name, 0, None, |parent, link, _| {
            let (target, link) = (c_name(target)?, c_name(link)?);
            if unsafe { libc::symlinkat(target.as_ptr(), parent, link.as_ptr()) } < 0 {
                return Err(Fault::Os(io::Error::last_os_error()));
            }

            Ok(())
        })
        .map_err(|walk| walk.at("symlinkat", &format!("{target} {name}")))
    }

    /// mode is chmod(2)'s, setuid, setgid and sticky included, as syscallMode hands them over.
    pub fn chmod(&self, name: &str, mode: u32) -> Result<()> {
        self.walk(name, 0, None, |parent, name, _| {
            after_resolving_symlink(parent, name, |cname| unsafe {
                libc::fchmodat(parent, cname, (mode & 0o7777) as libc::mode_t, libc::AT_SYMLINK_NOFOLLOW)
            })
        })
        .map_err(|walk| walk.at("chmodat", name))
    }

    pub fn chtimes(&self, name: &str, atime: Option<OffsetDateTime>, mtime: Option<OffsetDateTime>) -> Result<()> {
        let times = [timespec(atime), timespec(mtime)];

        self.walk(name, 0, None, |parent, name, _| {
            after_resolving_symlink(parent, name, |cname| unsafe {
                libc::utimensat(parent, cname, times.as_ptr(), libc::AT_SYMLINK_NOFOLLOW)
            })
        })
        .map_err(|walk| walk.at("chtimesat", name))
    }

    pub fn mkdir(&self, name: &str, perm: u32) -> Result<()> {
        if perm & 0o777 != perm {
            return Err(Error::io("mkdirat", name, Sentinel::UnsupportedMode.into()));
        }

        self.walk(name, MKDIR_FLAGS, None, |parent, name, _| Ok(mkdir_at(parent, name, perm)?)).map_err(|walk| walk.at("mkdirat", name))
    }

    pub fn mkdir_all(&self, full: &str, perm: u32) -> Result<()> {
        if perm & 0o777 != perm {
            return Err(Error::io("mkdirat", full, Sentinel::UnsupportedMode.into()));
        }

        let open_dir = move |parent: RawFd, name: &str| -> std::result::Result<OwnedFd, Fault> {
            let mut retried = false;

            loop {
                match open_dir_at(parent, name) {
                    Ok(fd) => return Ok(fd),
                    Err(Fault::Os(error)) => {
                        if retried || !is_not_exist(&error) {
                            return Err(Fault::Path("openat", error));
                        }

                        if let Err(error) = mkdir_at(parent, name, perm)
                            && !is_errno(&error, libc::EEXIST)
                        {
                            return Err(Fault::Path("mkdirat", error));
                        }

                        retried = true;
                    }
                    Err(fault) => return Err(fault),
                }
            }
        };

        let walked = self.walk(full, MKDIR_FLAGS, Some(&open_dir), |parent, name, _| {
            let Err(mut error) = mkdir_at(parent, name, perm) else {
                return Ok(());
            };

            if is_errno(&error, libc::EEXIST)
                && let Ok(info) = lstat_at(parent, name)
            {
                if info.is_dir() {
                    return Ok(());
                }

                if info.is_link() {
                    match self.stat(full) {
                        Ok(target) if target.is_dir() => return Ok(()),
                        Ok(_) => error = errno(libc::ENOTDIR),
                        Err(failure) if !failure.is_not_exist() => error = failure.into(),
                        Err(_) => {}
                    }
                }
            }

            Err(Fault::Path("mkdirat", error))
        });

        match walked {
            Ok(()) => Ok(()),
            Err(Walk::Os(source)) => Err(Error::io("mkdirat", full, source)),
            Err(Walk::Path { op, path, source }) => Err(Error::io(op, &path, source)),
        }
    }

    /// -1 leaves that id as it is.
    pub fn lchown(&self, name: &str, uid: i32, gid: i32) -> Result<()> {
        self.walk(name, 0, None, |parent, name, _| {
            let cname = c_name(name)?;
            retry(|| unsafe { libc::fchownat(parent, cname.as_ptr(), uid as libc::uid_t, gid as libc::gid_t, libc::AT_SYMLINK_NOFOLLOW) })?;

            Ok(())
        })
        .map_err(|walk| walk.at("lchownat", name))
    }

    pub fn remove(&self, name: &str) -> Result<()> {
        self.walk(name, 0, None, |parent, name, _| Ok(remove_at(parent, name)?)).map_err(|walk| walk.at("removeat", name))
    }

    pub fn remove_all(&self, name: &str) -> Result<()> {
        self.remove_all_counted(name).map(|_| ())
    }

    /// remove_all, telling how many entries it took away.
    pub fn remove_all_counted(&self, name: &str) -> Result<i64> {
        let mut removed = 0;
        let name = name.trim_end_matches('/');
        if name == "." || name.ends_with("/.") {
            return Err(Error::io("RemoveAll", name, errno(libc::EINVAL)));
        }

        let source = match self.walk(name, 0, None, |parent, base, _| remove_all_from(parent, base, &mut removed).map_err(Fault::Os)) {
            Ok(()) => return Ok(removed),
            Err(Walk::Os(source) | Walk::Path { source, .. }) => source,
        };

        if is_not_exist(&source) {
            return Ok(removed);
        }

        Err(Error::io("RemoveAll", name, source))
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.walk(from, 0, None, |old_parent, old_name, _| {
            self.walk(to, CREATING_DIRECTORY, None, |new_parent, new_name, new_ends_in_slash| {
                if new_ends_in_slash && !lstat_at(old_parent, old_name)?.is_dir() {
                    return Err(Fault::Os(errno(libc::ENOTDIR)));
                }

                if let Ok(existing) = lstat_at(new_parent, new_name)
                    && existing.is_dir()
                {
                    let moved = lstat_at(old_parent, old_name)?;
                    if new_name == old_name || !existing.same(&moved) {
                        return Err(Fault::Os(errno(libc::EEXIST)));
                    }
                }

                let (old_cname, new_cname) = (c_name(old_name)?, c_name(new_name)?);
                if unsafe { libc::renameat(old_parent, old_cname.as_ptr(), new_parent, new_cname.as_ptr()) } < 0 {
                    return Err(Fault::Os(io::Error::last_os_error()));
                }

                Ok(())
            })
            .map_err(Walk::into_fault)
        })
        .map_err(|walk| walk.at("renameat", &format!("{from} {to}")))
    }

    /// fs.ReadDir on the root's FS: names sorted, an invalid fs path refused.
    pub fn read_dir(&self, name: &str) -> Result<Vec<String>> {
        if !valid(name) {
            return Err(Error::io("readdir", name, Sentinel::Invalid.into()));
        }

        let file = self.open_file(name, libc::O_RDONLY, 0)?;
        let opened = join_path(&self.name, name);

        let mut names: Vec<String> = Listing::of(OwnedFd::from(file))
            .and_then(|mut listing| listing.next(usize::MAX))
            .map_err(|error| Error::io("readdirent", &opened, error))?
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        names.sort();

        Ok(names)
    }
}

fn remove_at(parent: RawFd, name: &str) -> io::Result<()> {
    let Err(file) = unlink_at(parent, name, 0) else {
        return Ok(());
    };

    match unlink_at(parent, name, libc::AT_REMOVEDIR) {
        Ok(()) => Ok(()),
        Err(folder) if !is_errno(&folder, libc::ENOTDIR) => Err(folder),
        Err(_) => Err(file),
    }
}

/// removeAllFrom, returning the underlying error RemoveAll keeps.
fn remove_all_from(parent: RawFd, base: &str, removed: &mut i64) -> io::Result<()> {
    let unlink = match unlink_at(parent, base, 0) {
        Ok(()) => {
            *removed += 1;
            return Ok(());
        }
        Err(error) if is_not_exist(&error) => return Ok(()),
        Err(error) => error,
    };

    // EPERM or EACCES may still be a folder whose entries can go first; anything else ends here.
    let Some(refused) = unlink.raw_os_error().filter(|code| [libc::EISDIR, libc::EPERM, libc::EACCES].contains(code)) else {
        return Err(unlink);
    };

    let mut recursed: Option<io::Error> = None;

    loop {
        let mut listing = match open_dir_at(parent, base) {
            Ok(fd) => Listing::of(fd)?,
            Err(Fault::Os(error)) if is_not_exist(&error) => return Ok(()),
            Err(Fault::Os(error)) if is_errno(&error, libc::ENOTDIR) => return Err(unlink),
            Err(Fault::Os(error) | Fault::Path(_, error)) => {
                recursed = Some(error);
                break;
            }
            Err(Fault::Symlink(_)) => {
                recursed = Some(errno(refused));
                break;
            }
        };

        let mut read;

        loop {
            let names = match listing.next(READ_BATCH) {
                Ok(names) => names,
                Err(error) if is_not_exist(&error) => return Ok(()),
                Err(error) => return Err(error),
            };

            read = names.len();
            let mut failed = 0;

            for (name, _) in &names {
                if let Err(error) = remove_all_from(listing.fd(), name, removed) {
                    failed += 1;
                    recursed.get_or_insert(error);
                }
            }

            if failed != READ_BATCH {
                break;
            }
        }

        drop(listing);

        if read < READ_BATCH {
            break;
        }
    }

    match unlink_at(parent, base, libc::AT_REMOVEDIR) {
        Ok(()) => {
            *removed += 1;
            Ok(())
        }
        Err(error) if is_not_exist(&error) => Ok(()),
        Err(error) => Err(recursed.unwrap_or(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_splits_into_the_parts_go_walks() {
        let none: [String; 0] = [];

        assert_eq!(split("a//b/./c/", &none, &none).unwrap(), (vec!["a".into(), "b".into(), "c".into()], true));
        assert_eq!(split("./a", &none, &none).unwrap(), (vec!["a".into()], false));
        assert_eq!(split("..", &none, &none).unwrap(), (vec!["..".into()], false));
        assert_eq!(split(".", &["x".into()], &["y".into()]).unwrap(), (vec!["x".into(), "y".into()], false));
        assert_eq!(split("/etc", &none, &none).unwrap_err().to_string(), "path escapes from parent");
        assert_eq!(split("", &none, &none).unwrap_err().to_string(), "empty path");
    }

    #[test]
    fn a_root_refuses_what_leaves_it_and_names_the_refusal_as_go() {
        let (outside, root) = (TempDir::new(), TempDir::new());
        std::fs::write(outside.join("shadow"), "root:x\n").unwrap();
        std::os::unix::fs::symlink(outside.join("shadow"), root.join("planted")).unwrap();

        let scoped = Root::open(root.path()).unwrap();

        assert_eq!(scoped.stat("planted").unwrap_err().to_string(), "statat planted: path escapes from parent");
        assert_eq!(scoped.open_file("../x", libc::O_RDONLY, 0).unwrap_err().to_string(), "openat ../x: path escapes from parent");
        assert_eq!(scoped.read_dir("../x").unwrap_err().to_string(), "readdir ../x: invalid argument");
        assert!(scoped.lstat("planted").unwrap().is_link());
        assert!(scoped.stat("absent").unwrap_err().is_not_exist());
        assert_eq!(scoped.rename("absent", "b").unwrap_err().to_string(), "renameat absent b: no such file or directory");
        assert_eq!(scoped.remove_all("").unwrap_err().to_string(), "RemoveAll : empty path");
        assert!(scoped.remove_all("absent/deeper").is_ok());
    }

    struct TempDir(String);

    impl TempDir {
        fn new() -> TempDir {
            static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

            let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("pupitre-root-{}-{made}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();

            TempDir(path.to_string_lossy().into_owned())
        }

        fn path(&self) -> &str {
            &self.0
        }

        fn join(&self, name: &str) -> String {
            format!("{}/{name}", self.0)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
