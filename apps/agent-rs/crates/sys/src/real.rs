mod account;
pub(crate) mod path;
mod process;
pub(crate) mod root;

use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, IntoRawFd};
use std::sync::atomic::{AtomicU64, Ordering};

use time::OffsetDateTime;

use self::path::{base, dir, inside, is_abs, join, join_path};
use self::root::{Info, Listing, Root, errno, is_errno, open_at, stat_at, stat_fd};
use crate::error::Sentinel;
use crate::signal::{kill, signal_as};
use crate::trusted::{MAX_LINK_HOPS, components, enter, open_dir, open_entry, open_parent, open_regular};
use crate::{
    Command, Created, DEFAULT_MODE, Entry, Error, KEEP_MODE, NODE_DIR, NODE_FILE, NODE_LINK, NODE_SPECIAL, Node, Output, Ranged, Result,
    Sys,
};

/// The machine itself: commands, files and processes, as root or as the account a command names.
#[derive(Clone, Copy, Debug, Default)]
pub struct Real;

impl Sys for Real {
    fn run(&self, cmd: Command) -> Result<Output> {
        process::run(cmd)
    }

    fn stream(&self, cmd: Command, emit: &mut dyn FnMut(&str)) -> Result<()> {
        process::stream(cmd, emit)
    }

    fn read_file(&self, path: &str) -> Result<Vec<u8>> {
        let mut file = File::open(path).map_err(|error| Error::io("open", path, error))?;

        read_all(&mut file, path)
    }

    /// O_NONBLOCK so the open never waits on a pipe; a non-regular file is refused before a byte is read.
    fn read_file_in(&self, root: &str, rel: &str) -> Result<Vec<u8>> {
        let scoped = Root::open(root)?;
        let mut file = scoped.open_file(rel, libc::O_RDONLY | libc::O_NONBLOCK, 0)?;
        let named = join_path(scoped.name(), rel);

        let info = stat_fd(&file).map_err(|error| Error::io("stat", &named, error))?;
        if !info.is_regular() {
            return Err(Error::io("read", rel, Sentinel::NotRegular.into()));
        }

        read_all(&mut file, &named)
    }

    fn list_in(&self, root: &str, rel: &str) -> Result<Vec<Node>> {
        Ok(self.list_first_in(root, rel, usize::MAX)?.0)
    }

    fn list_first_in(&self, root: &str, rel: &str, max: usize) -> Result<(Vec<Node>, bool)> {
        let scoped = Root::open(root)?;
        let at = inside(rel);
        let names = scoped.read_dir(&at)?;
        let more = names.len() > max;

        let nodes = names
            .into_iter()
            .take(max)
            .filter_map(|name| scoped.lstat(&join(&[&at, &name])).ok().map(|info| node_of(&name, &info)))
            .collect();

        Ok((nodes, more))
    }

    fn stat_in(&self, root: &str, rel: &str) -> Result<Node> {
        let scoped = Root::open(root)?;
        let name = inside(rel);

        let info = scoped.lstat(&name)?;
        let mut node = node_of(&base(&name), &info);
        if node.kind != NODE_LINK {
            return Ok(node);
        }

        // Described by its target; the root is what refuses a target outside it.
        let target = scoped.stat(&name)?;

        node.size_bytes = target.size;
        node.modified_at = target.mtime;
        node.mode = target.perm();

        Ok(node)
    }

    fn write_file_in(&self, root: &str, rel: &str, owner: &str, data: &[u8]) -> Result<()> {
        let scoped = Root::open(root)?;
        let target = resolve_links(&scoped, &inside(rel))?;
        let folder = scoped.open_root(&inside(&dir(&target)))?;
        let name = base(&target);

        let (mut mode, mut uid, mut gid) = (DEFAULT_MODE, -1, -1);
        match folder.lstat(&name) {
            Ok(existing) if existing.is_regular() => {
                mode = existing.perm();
                (uid, gid) = (existing.uid as i32, existing.gid as i32);
            }
            _ if !owner.is_empty() => (uid, gid) = ids_of(owner, "")?,
            _ => {}
        }

        replace(&folder, &name, data, mode, uid, gid)
    }

    fn mkdir_in(&self, root: &str, rel: &str, owner: &str) -> Result<()> {
        let scoped = Root::open(root)?;
        let mut created = Vec::new();
        let mut at = inside(rel);

        // Go walks "/" forever on an absolute rel; stopping there leaves the refusal to MkdirAll.
        while at != "." && at != "/" {
            if scoped.lstat(&at).is_ok() {
                break;
            }

            let parent = dir(&at);
            created.push(at);
            at = parent;
        }

        scoped.mkdir_all(&inside(rel), 0o755)?;

        if owner.is_empty() {
            return Ok(());
        }

        let (uid, gid) = ids_of(owner, "")?;
        for folder in &created {
            scoped.lchown(folder, uid, gid)?;
        }

        Ok(())
    }

    fn rename_in(&self, root: &str, from: &str, to: &str) -> Result<()> {
        Root::open(root)?.rename(&inside(from), &inside(to))
    }

    fn remove_in(&self, root: &str, rel: &str, recursive: bool) -> Result<()> {
        let scoped = Root::open(root)?;

        if recursive {
            return scoped.remove_all(&inside(rel));
        }

        scoped.remove(&inside(rel))
    }

    fn remove_all_in(&self, root: &str, rel: &str) -> Result<i64> {
        Root::open(root)?.remove_all_counted(&inside(rel))
    }

    fn create_in(&self, root: &str, rel: &str, owner: &str) -> Result<Box<dyn Write + Send>> {
        Ok(Box::new(Handle::create(root, rel, owner)?))
    }

    fn create_in_file(&self, root: &str, rel: &str, owner: &str) -> Result<Box<dyn Created>> {
        Ok(Box::new(Handle::create(root, rel, owner)?))
    }

    fn read_dir(&self, path: &str) -> Result<Vec<Entry>> {
        let fd = open_at(libc::AT_FDCWD, path, libc::O_RDONLY, 0).map_err(|error| Error::io("open", path, error))?;
        let unreadable = |error| Error::io("readdirent", path, error);

        let mut listing = Listing::of(fd).map_err(unreadable)?;
        let mut entries = Vec::new();

        for (name, kind) in listing.next(usize::MAX).map_err(unreadable)? {
            let dir = match kind {
                libc::DT_UNKNOWN => match stat_at(listing.fd(), &name, libc::AT_SYMLINK_NOFOLLOW) {
                    Ok(info) => info.is_dir(),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(Error::io("lstat", &format!("{path}/{name}"), error)),
                },
                kind => kind == libc::DT_DIR,
            };

            entries.push(Entry { name, dir });
        }

        entries.sort_by(|a, b| a.name.cmp(&b.name));

        Ok(entries)
    }

    /// The new inode keeps the existing owner, and the asked mode tightens a file an earlier run left too open.
    fn write_file(&self, path: &str, data: &[u8], mode: u32) -> Result<()> {
        let (folder, name) = open_parent(path)?;

        let (mut mode, mut uid, mut gid) = (mode, -1, -1);
        if let Ok(existing) = folder.lstat(&name)
            && existing.is_regular()
        {
            if mode == KEEP_MODE {
                mode = existing.perm();
            }

            (uid, gid) = (existing.uid as i32, existing.gid as i32);
        }

        if mode == KEEP_MODE {
            mode = DEFAULT_MODE;
        }

        match replace(&folder, &name, data, mode, uid, gid) {
            // A bind-mounted file — /etc/hosts in a container — cannot be replaced, only rewritten where it stands.
            Err(error) if error.errno() == Some(libc::EBUSY) => rewrite(&folder, &name, data),
            other => other,
        }
    }

    fn append_file(&self, path: &str, data: &[u8], owner: &str) -> Result<()> {
        let (folder, name) = open_parent(path)?;
        let named = join_path(folder.name(), &name);

        let mut file = match folder.open_file(&name, libc::O_WRONLY | libc::O_APPEND | libc::O_CREAT | libc::O_EXCL, 0o644) {
            Ok(file) => {
                chown_handle(&file, owner, &named)?;
                file
            }
            Err(error) if is_exist(&error) => open_entry(&folder, &name, libc::O_WRONLY | libc::O_APPEND)?.0,
            Err(error) => return Err(error),
        };

        file.write_all(data).map_err(|error| Error::io("write", &named, error))
    }

    fn stat(&self, path: &str) -> Result<(i64, OffsetDateTime)> {
        let info = stat_at(libc::AT_FDCWD, path, libc::AT_SYMLINK_NOFOLLOW).map_err(|error| Error::io("lstat", path, error))?;

        if !info.is_regular() {
            return Err(Error::io("stat", path, errno(libc::EINVAL)));
        }

        Ok((info.size, info.mtime))
    }

    fn remove(&self, path: &str) -> Result<()> {
        match open_parent(path).and_then(|(folder, name)| folder.remove(&name)) {
            Err(error) if error.is_not_exist() => Ok(()),
            other => other,
        }
    }

    fn exists(&self, path: &str) -> Result<bool> {
        match stat_at(libc::AT_FDCWD, path, 0) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(Error::io("stat", path, error)),
        }
    }

    fn chown(&self, path: &str, user: &str, group: &str) -> Result<()> {
        let (uid, gid) = ids_of(user, group)?;
        let (folder, name) = open_parent(path)?;

        folder.lchown(&name, uid, gid)
    }

    fn owner(&self, path: &str) -> Result<String> {
        let info = stat_at(libc::AT_FDCWD, path, libc::AT_SYMLINK_NOFOLLOW).map_err(|error| Error::io("lstat", path, error))?;

        Ok(account::lookup_id(&info.uid.to_string())?.name)
    }

    /// Each folder made is entered only once checked to be the one made: a link swapped in for it is refused.
    fn mkdir_all(&self, path: &str, mode: u32) -> Result<()> {
        let parts = components(path);
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();

        let mut existing = parts.len();
        let mut opened = None;

        loop {
            match open_dir(&format!("/{}", join(&parts[..existing]))) {
                Ok(folder) => {
                    opened = Some(folder);
                    break;
                }
                Err(error) if !error.is_not_exist() => return Err(error),
                Err(_) if existing == 0 => break,
                Err(_) => existing -= 1,
            }
        }

        let Some(mut folder) = opened else {
            return Err(Error::io("mkdir", path, Sentinel::NotExist.into()));
        };

        for name in &parts[existing..] {
            if let Err(error) = folder.mkdir(name, mode)
                && !is_exist(&error)
            {
                return Err(error);
            }

            let seen = folder.lstat(name)?;
            folder = enter(&folder, name, &seen).map_err(|error| Error::io("mkdir", path, error))?;
        }

        Ok(())
    }

    fn signal(&self, pid: i32, owner: &str, signal: i32) -> Result<()> {
        if owner.is_empty() {
            return kill(pid, signal);
        }

        // ps prints a uid in place of a name too long for its column.
        let uid = match account::atoi(owner) {
            Some(uid) => uid as i32,
            None => ids_of(owner, "")?.0,
        };

        signal_as(pid, uid, signal)
    }

    fn ranged(&self) -> Option<&dyn Ranged> {
        Some(self)
    }
}

impl Ranged for Real {
    fn read_tail(&self, path: &str, max: i64) -> Result<Vec<u8>> {
        let (mut file, named) = open_regular(path)?;
        let info = stat_fd(&file).map_err(|error| Error::io("stat", &named, error))?;

        seek(&mut file, &named, (info.size - max).max(0))?;

        read_all(&mut file, &named)
    }

    fn read_from(&self, path: &str, offset: i64) -> Result<Vec<u8>> {
        let (mut file, named) = open_regular(path)?;
        let info = stat_fd(&file).map_err(|error| Error::io("stat", &named, error))?;

        let offset = if offset > info.size { 0 } else { offset };
        seek(&mut file, &named, offset)?;

        read_all(&mut file, &named)
    }
}

/// The *os.File Root.OpenFile returns: every failure names the file, as its PathError does.
struct Handle {
    file: File,
    named: String,
}

impl Handle {
    fn create(root: &str, rel: &str, owner: &str) -> Result<Handle> {
        let scoped = Root::open(root)?;
        let folder = scoped.open_root(&inside(&dir(rel)))?;
        let name = base(rel);

        if let Err(error) = folder.remove(&name)
            && !error.is_not_exist()
        {
            return Err(error);
        }

        let file = folder.open_file(&name, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL, 0o600)?;
        let named = join_path(folder.name(), &name);

        if let Err(error) = chown_handle(&file, owner, &named) {
            drop(file);
            let _ = folder.remove(&name);

            return Err(error);
        }

        Ok(Handle { file, named })
    }
}

impl Write for Handle {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.file.write(buf).map_err(|error| Error::io("write", &self.named, error).into())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Created for Handle {
    fn sync_all(&mut self) -> std::io::Result<()> {
        self.file.sync_all().map_err(|error| Error::io("sync", &self.named, error).into())
    }

    fn close(self: Box<Self>) -> std::io::Result<()> {
        let Handle { file, named } = *self;

        if unsafe { libc::close(file.into_raw_fd()) } < 0 {
            return Err(Error::io("close", &named, std::io::Error::last_os_error()).into());
        }

        Ok(())
    }
}

fn read_all(file: &mut File, named: &str) -> Result<Vec<u8>> {
    let mut content = Vec::new();
    file.read_to_end(&mut content).map_err(|error| Error::io("read", named, error))?;

    Ok(content)
}

fn seek(file: &mut File, named: &str, offset: i64) -> Result<()> {
    let Ok(offset) = u64::try_from(offset) else {
        return Err(Error::io("seek", named, errno(libc::EINVAL)));
    };

    file.seek(SeekFrom::Start(offset)).map_err(|error| Error::io("seek", named, error))?;

    Ok(())
}

/// errors.Is(err, fs.ErrExist), which an errno meets as EEXIST or ENOTEMPTY.
fn is_exist(error: &Error) -> bool {
    matches!(error.errno(), Some(libc::EEXIST | libc::ENOTEMPTY))
}

fn node_of(name: &str, info: &Info) -> Node {
    let kind = if info.is_link() {
        NODE_LINK
    } else if info.is_dir() {
        NODE_DIR
    } else if !info.is_regular() {
        NODE_SPECIAL
    } else {
        NODE_FILE
    };

    Node { name: name.to_string(), kind, size_bytes: info.size, modified_at: info.mtime, mode: info.perm() }
}

/// Written through while every hop stays under root; an absolute or climbing target and an endless chain are refused.
fn resolve_links(scoped: &Root, rel: &str) -> Result<String> {
    let mut rel = rel.to_string();

    for _ in 0..MAX_LINK_HOPS {
        match scoped.lstat(&rel) {
            Ok(info) if info.is_link() => {}
            _ => return Ok(rel),
        }

        let target = scoped.readlink(&rel)?;
        if is_abs(&target) {
            return Err(Error::io("openat", &rel, errno(libc::EXDEV)));
        }

        rel = inside(&join(&[&dir(&rel), &target]));
        if rel == ".." || rel.starts_with("../") {
            return Err(Error::io("openat", &rel, errno(libc::EXDEV)));
        }
    }

    Err(Error::io("openat", &rel, errno(libc::ELOOP)))
}

/// Renamed over name from a file written beside it: a link at the name is replaced, never written through.
fn replace(folder: &Root, name: &str, data: &[u8], mode: u32, uid: i32, gid: i32) -> Result<()> {
    let (mut temporary, temporary_name) = neighbour(folder, name)?;
    let named = join_path(folder.name(), &temporary_name);

    let written = (|| {
        temporary.write_all(data).map_err(|error| Error::io("write", &named, error))?;

        if unsafe { libc::fchmod(temporary.as_raw_fd(), mode as libc::mode_t) } < 0 {
            return Err(Error::io("chmod", &named, std::io::Error::last_os_error()));
        }

        if uid >= 0 {
            fchown(&temporary, uid, gid).map_err(|error| Error::io("chown", &named, error))?;
        }

        temporary.sync_all().map_err(|error| Error::io("sync", &named, error))
    })();

    if let Err(error) = written {
        drop(temporary);
        let _ = folder.remove(&temporary_name);

        return Err(error);
    }

    if unsafe { libc::close(temporary.into_raw_fd()) } < 0 {
        let error = Error::io("close", &named, std::io::Error::last_os_error());
        let _ = folder.remove(&temporary_name);

        return Err(error);
    }

    folder.rename(&temporary_name, name).inspect_err(|_| {
        let _ = folder.remove(&temporary_name);
    })
}

/// The file is written next to the one it replaces, so the rename that publishes it never crosses a file system.
fn neighbour(folder: &Root, name: &str) -> Result<(File, String)> {
    for _ in 0..10 {
        let candidate = format!(".{name}.{}", base36(random()));

        match folder.open_file(&candidate, libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, 0o600) {
            Ok(file) => return Ok((file, candidate)),
            Err(error) if is_exist(&error) => continue,
            Err(error) => return Err(error),
        }
    }

    Err(Sentinel::Exist.into())
}

fn random() -> u64 {
    static DRAWN: AtomicU64 = AtomicU64::new(0);

    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(DRAWN.fetch_add(1, Ordering::Relaxed));
    hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());

    hasher.finish()
}

/// strconv.FormatUint(value, 36).
fn base36(mut value: u64) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

    let mut digits = Vec::new();
    loop {
        digits.push(DIGITS[(value % 36) as usize]);
        value /= 36;

        if value == 0 {
            break;
        }
    }

    digits.reverse();

    String::from_utf8(digits).unwrap_or_default()
}

fn rewrite(folder: &Root, name: &str, data: &[u8]) -> Result<()> {
    let (mut file, _) = open_entry(folder, name, libc::O_WRONLY)?;
    let named = join_path(folder.name(), name);

    file.set_len(0).map_err(|error| Error::io("truncate", &named, error))?;

    file.write_all(data).map_err(|error| Error::io("write", &named, error))
}

fn fchown(file: &File, uid: i32, gid: i32) -> std::io::Result<()> {
    loop {
        if unsafe { libc::fchown(file.as_raw_fd(), uid as libc::uid_t, gid as libc::gid_t) } == 0 {
            return Ok(());
        }

        let error = std::io::Error::last_os_error();
        if !is_errno(&error, libc::EINTR) {
            return Err(error);
        }
    }
}

fn chown_handle(file: &File, owner: &str, named: &str) -> Result<()> {
    if owner.is_empty() {
        return Ok(());
    }

    let (uid, gid) = ids_of(owner, "")?;

    fchown(file, uid, gid).map_err(|error| Error::io("chown", named, error))
}

fn ids_of(owner: &str, group: &str) -> Result<(i32, i32)> {
    let found = account::lookup(owner)?;
    let uid = number(&found.uid)?;
    let gid = number(&found.gid)?;

    if group.is_empty() {
        return Ok((uid, gid));
    }

    Ok((uid, number(&account::lookup_group(group)?)?))
}

fn number(id: &str) -> Result<i32> {
    account::atoi(id).map(|id| id as i32).ok_or_else(|| Error::message(gocompat::sprintf!("strconv.Atoi: parsing %q: invalid syntax", id)))
}
