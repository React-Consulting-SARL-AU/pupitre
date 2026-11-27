use std::collections::BTreeMap;
use std::fs::{self, Metadata};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::{error, fmt};

use sha2::{Digest, Sha256};
use time::OffsetDateTime;

mod extract;
mod tar;

pub use extract::{Owner, UNCHANGED, extract, extract_in, lookup, make_dirs, staging, swap};

pub const WHOLE: &str = ".";

pub type Skip = Box<dyn Fn(&str, bool) -> bool + Send + Sync>;

/// With an area, a root or entry that is a link is followed as long as it ends inside the area; without one, no link is.
#[derive(Default)]
pub struct Source {
    pub root: String,
    pub entries: Vec<String>,
    pub skip: Option<Skip>,
    pub area: String,
}

#[derive(Debug)]
pub enum ArchiveError {
    Io(io::Error),
    Sys(sys::Error),
    Outside { path: String, target: String },
    Unsafe { name: String },
    Oversized { name: String, size: u64, limit: u64 },
}

impl ArchiveError {
    fn not_found(&self) -> bool {
        match self {
            ArchiveError::Io(error) => error.kind() == io::ErrorKind::NotFound,
            ArchiveError::Sys(error) => error.is_not_exist(),
            _ => false,
        }
    }
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArchiveError::Io(error) => error.fmt(f),
            ArchiveError::Sys(error) => error.fmt(f),
            ArchiveError::Outside { path, target } => write!(f, "{path} leads to {target}, outside the folders a backup reads"),
            ArchiveError::Unsafe { name } => write!(f, "unsafe entry in the archive: {name}"),
            ArchiveError::Oversized { name, size, limit } => write!(f, "{name}: {size} bytes, over {limit}"),
        }
    }
}

impl error::Error for ArchiveError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            ArchiveError::Io(error) => Some(error),
            ArchiveError::Sys(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for ArchiveError {
    fn from(error: io::Error) -> ArchiveError {
        ArchiveError::Io(error)
    }
}

impl From<sys::Error> for ArchiveError {
    fn from(error: sys::Error) -> ArchiveError {
        ArchiveError::Sys(error)
    }
}

pub fn resolve(full: &str, area: &str) -> Result<String, ArchiveError> {
    let resolved = fs::canonicalize(full)?;
    let bound = fs::canonicalize(area)?;

    let resolved = resolved.to_string_lossy().into_owned();
    if !within(&bound.to_string_lossy(), &resolved) {
        return Err(ArchiveError::Outside { path: full.to_string(), target: resolved });
    }

    Ok(resolved)
}

pub fn excluding_dirs(names: Vec<String>) -> Skip {
    Box::new(move |rel, dir| dir && names.iter().any(|name| name == base(rel)))
}

pub fn excluding_paths(paths: Vec<String>) -> Skip {
    Box::new(move |rel, _| paths.iter().any(|path| path == rel))
}

type Visit<'a> = dyn FnMut(&[u8], &Path, &Metadata, &[u8]) -> Result<(), ArchiveError> + 'a;

impl Source {
    /// The same walk, in lexical order, feeds the archive and its fingerprint.
    fn walk(&self, each: &mut Visit<'_>) -> Result<(), ArchiveError> {
        let root = match self.walk_root() {
            Err(error) if error.not_found() => return Ok(()),
            outcome => outcome?,
        };

        for entry in &self.entries {
            self.walk_entry(&root, entry, each)?;
        }

        Ok(())
    }

    fn walk_root(&self) -> Result<String, ArchiveError> {
        match self.area.is_empty() {
            true => Ok(self.root.clone()),
            false => resolve(&self.root, &self.area),
        }
    }

    /// A link entry is walked where it leads but named as the entry, so a restore puts it back under that name.
    fn walk_entry(&self, root: &str, entry: &str, each: &mut Visit<'_>) -> Result<(), ArchiveError> {
        let start = join(&[root, entry]);

        let info = match fs::symlink_metadata(&start) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            outcome => outcome?,
        };

        if info.file_type().is_symlink() && !self.area.is_empty() {
            let resolved = resolve(&start, &self.area)?;
            let info = fs::symlink_metadata(&resolved)?;

            return self.walk_tree(Path::new(&resolved), entry.as_bytes(), Path::new(&resolved), &info, each);
        }

        self.walk_tree(Path::new(&clean(root)), b"", Path::new(&start), &info, each)
    }

    fn walk_tree(&self, base: &Path, prefix: &[u8], full: &Path, info: &Metadata, each: &mut Visit<'_>) -> Result<(), ArchiveError> {
        let rel = named(prefix, &relative(base, full));
        let dir = info.is_dir();

        if rel != WHOLE.as_bytes() && self.skip.as_ref().is_some_and(|skip| skip(&String::from_utf8_lossy(&rel), dir)) {
            return Ok(());
        }

        self.visit(&rel, full, info, each)?;

        if !dir {
            return Ok(());
        }

        let mut names = match fs::read_dir(full) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            listing => listing?.map(|entry| entry.map(|entry| entry.file_name())).collect::<io::Result<Vec<_>>>()?,
        };
        names.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));

        for name in names {
            let child = full.join(&name);

            match fs::symlink_metadata(&child) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
                Ok(info) => self.walk_tree(base, prefix, &child, &info, each)?,
            }
        }

        Ok(())
    }

    /// A link is kept only when it points under the root; sockets, pipes and devices never are.
    fn visit(&self, rel: &[u8], full: &Path, info: &Metadata, each: &mut Visit<'_>) -> Result<(), ArchiveError> {
        let kind = info.file_type();

        if kind.is_symlink() {
            return match fs::read_link(full) {
                Ok(target) if inside(&self.root, &String::from_utf8_lossy(rel), &target.to_string_lossy()) => {
                    each(rel, full, info, target.as_os_str().as_bytes())
                }
                _ => Ok(()),
            };
        }

        if kind.is_dir() || kind.is_file() {
            return each(rel, full, info, b"");
        }

        Ok(())
    }
}

fn named(prefix: &[u8], rel: &[u8]) -> Vec<u8> {
    match (prefix, rel) {
        (b"" | b".", _) => rel.to_vec(),
        (_, b".") => prefix.to_vec(),
        _ => [prefix, b"/", rel].concat(),
    }
}

fn relative(base: &Path, full: &Path) -> Vec<u8> {
    match full.strip_prefix(base) {
        Ok(rest) if rest.as_os_str().is_empty() => WHOLE.as_bytes().to_vec(),
        Ok(rest) => rest.as_os_str().as_bytes().to_vec(),
        Err(_) => full.as_os_str().as_bytes().to_vec(),
    }
}

/// filepath's Inside: a target, relative to its link's folder or absolute, that stays under the root.
pub fn inside(root: &str, rel: &str, target: &str) -> bool {
    let resolved = match target.starts_with('/') {
        true => clean(target),
        false => join(&[root, &dir(rel), target]),
    };

    within(&clean(root), &resolved)
}

fn within(root: &str, candidate: &str) -> bool {
    candidate == root || candidate.strip_prefix(root).is_some_and(|rest| rest.starts_with('/'))
}

/// A file that grows or shrinks while read is cut or padded to the size its header announced.
pub fn write(out: &mut dyn Write, source: &Source) -> Result<(), ArchiveError> {
    source.walk(&mut |rel, full, info, target| {
        if info.is_file() {
            return write_file(out, rel, full, info);
        }

        let typeflag = if info.is_dir() { tar::TYPE_DIR } else { tar::TYPE_SYMLINK };
        let name = entry_name(rel, info.is_dir());

        let header =
            tar::Header { name: &name, typeflag, mode: header_mode(info), size: 0, mtime: rounded_seconds(info), linkname: target };

        Ok(tar::write_header(out, &header)?)
    })?;

    Ok(tar::finish(out)?)
}

/// Opened as the walk saw it or not at all: a file swapped since for a link, a pipe or another file is left out.
fn write_file(out: &mut dyn Write, rel: &[u8], full: &Path, walked: &Metadata) -> Result<(), ArchiveError> {
    let file = match fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(full) {
        Err(error) if error.kind() == io::ErrorKind::NotFound || error.raw_os_error() == Some(libc::ELOOP) => return Ok(()),
        outcome => outcome?,
    };

    let info = file.metadata()?;
    if !info.is_file() || info.dev() != walked.dev() || info.ino() != walked.ino() {
        return Ok(());
    }

    let size = info.len() as i64;
    let header =
        tar::Header { name: rel, typeflag: tar::TYPE_REG, mode: header_mode(&info), size, mtime: rounded_seconds(&info), linkname: b"" };
    tar::write_header(out, &header)?;

    let copied = io::copy(&mut (&file).take(info.len()), out)?;
    io::copy(&mut io::repeat(0).take(info.len() - copied), out)?;

    Ok(tar::pad(out, size)?)
}

/// tar.FileInfoHeader's mode: the permissions, setuid, setgid and sticky bits.
fn header_mode(info: &Metadata) -> i64 {
    i64::from(info.mode() & 0o7777)
}

/// archive/tar rounds a time to the second when no format is asked for.
fn rounded_seconds(info: &Metadata) -> i64 {
    (i128::from(info.mtime()) * 1_000_000_000 + i128::from(info.mtime_nsec()) + 500_000_000).div_euclid(1_000_000_000) as i64
}

fn entry_name(rel: &[u8], dir: bool) -> Vec<u8> {
    match dir && rel != WHOLE.as_bytes() {
        true => [rel, b"/"].concat(),
        false => rel.to_vec(),
    }
}

/// Digests every path, kind, size, mode, date and link without reading a byte of content.
pub fn fingerprint(source: &Source, flavor: &str) -> Result<String, ArchiveError> {
    let mut digest = Sha256::new();
    digest.update(format!("{flavor}\n"));

    source.walk(&mut |rel, _, info, target| {
        let kind = info.file_type();
        let (type_text, size) = if kind.is_dir() {
            ("d---------", 0)
        } else if kind.is_symlink() {
            ("L---------", info.len())
        } else {
            ("----------", info.len())
        };
        let nanos = i128::from(info.mtime()) * 1_000_000_000 + i128::from(info.mtime_nsec());

        digest.update(rel);
        digest.update(format!("\0{type_text}\0{size}\0{:o}\0{nanos}\0", info.mode() & 0o777));
        digest.update(target);
        digest.update(b"\n");

        Ok(())
    })?;

    Ok(hex(&digest.finalize()))
}

pub struct ArchivedFile {
    pub name: String,
    pub content: Vec<u8>,
    pub mode: u32,
    pub modified: OffsetDateTime,
}

pub fn write_files(out: &mut dyn Write, files: &[ArchivedFile]) -> io::Result<()> {
    for file in files {
        let mtime = match file.modified == gocompat::time::ZERO {
            true => 0,
            false => (file.modified.unix_timestamp_nanos() + 500_000_000).div_euclid(1_000_000_000) as i64,
        };

        let header = tar::Header {
            name: file.name.as_bytes(),
            typeflag: tar::TYPE_REG,
            mode: i64::from(file.mode & 0o777),
            size: file.content.len() as i64,
            mtime,
            linkname: b"",
        };

        tar::write_header(out, &header)?;
        out.write_all(&file.content)?;
        tar::pad(out, header.size)?;
    }

    tar::finish(out)
}

pub fn read_files(input: impl Read, limit: u64) -> Result<BTreeMap<String, Vec<u8>>, ArchiveError> {
    let mut archive = ::tar::Archive::new(input);
    let mut files = BTreeMap::new();

    for entry in archive.entries()? {
        let mut entry = entry?;

        let raw = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let name = clean_name(&raw).ok_or(ArchiveError::Unsafe { name: raw })?;

        if entry.header().entry_type() != ::tar::EntryType::Regular {
            continue;
        }

        if entry.size() > limit {
            return Err(ArchiveError::Oversized { name, size: entry.size(), limit });
        }

        let mut content = Vec::new();
        entry.read_to_end(&mut content)?;
        files.insert(name, content);
    }

    Ok(files)
}

/// An archive name made safe to join under a root, or None when it is absolute or climbs out.
pub fn clean_name(name: &str) -> Option<String> {
    if name.is_empty() || name.starts_with('/') {
        return None;
    }

    let cleaned = clean(name.strip_suffix('/').unwrap_or(name));
    if cleaned == ".." || cleaned.starts_with("../") {
        return None;
    }

    Some(cleaned)
}

/// path.Clean.
pub(crate) fn clean(path: &str) -> String {
    String::from_utf8_lossy(&clean_bytes(path.as_bytes())).into_owned()
}

pub(crate) fn clean_bytes(path: &[u8]) -> Vec<u8> {
    let rooted = path.first() == Some(&b'/');
    let mut kept: Vec<&[u8]> = Vec::new();

    for element in path.split(|byte| *byte == b'/') {
        match element {
            b"" | b"." => {}
            b".." if kept.last().is_some_and(|last| *last != b"..") => {
                kept.pop();
            }
            b".." if rooted => {}
            _ => kept.push(element),
        }
    }

    let joined = kept.join(&b'/');

    match (rooted, joined.is_empty()) {
        (true, _) => [b"/", joined.as_slice()].concat(),
        (false, true) => b".".to_vec(),
        (false, false) => joined,
    }
}

/// filepath.Join: the non-empty elements, slash-separated, then cleaned.
pub(crate) fn join(elements: &[&str]) -> String {
    let kept: Vec<&str> = elements.iter().copied().filter(|element| !element.is_empty()).collect();

    match kept.is_empty() {
        true => String::new(),
        false => clean(&kept.join("/")),
    }
}

/// path.Dir.
pub(crate) fn dir(path: &str) -> String {
    clean(&path[..path.rfind('/').map_or(0, |at| at + 1)])
}

/// path.Base.
pub(crate) fn base(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');

    match trimmed.rfind('/') {
        Some(at) => &trimmed[at + 1..],
        None if trimmed.is_empty() && !path.is_empty() => "/",
        None if trimmed.is_empty() => ".",
        None => trimmed,
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests;
