use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use contract::{FileEntry, FileList, FilePath, FileRemoved, FileStat, FileWritten};
use i18n::t;
use sha2::{Digest, Sha256};
use sys::{NODE_DIR, Node, Sentinel, user};
use time::UtcOffset;

use crate::{Reader, Result, bad};

pub(crate) const FILE_CHUNK_BYTES: usize = 48 * 1024;
pub(crate) const FILE_LIST_LIMIT: usize = 2000;
pub(crate) const FILE_TEXT_MAX_BYTES: i64 = 1 << 20;
pub(crate) const FILE_IMAGE_MAX_BYTES: i64 = 16 << 20;
pub(crate) const FILE_WRITE_MAX_BYTES: usize = 1 << 20;

pub(crate) const MEDIA_TYPE_TEXT: &str = "text/plain";

const IMAGE_MEDIA_TYPES: [(&str, &str); 7] = [
    (".png", "image/png"),
    (".jpg", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".gif", "image/gif"),
    (".webp", "image/webp"),
    (".avif", "image/avif"),
    (".svg", "image/svg+xml"),
];

const EPERM: i32 = 1;
const EACCES: i32 = 13;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileContent {
    pub path: String,
    pub media_type: String,
    pub size_bytes: i64,
    pub digest: String,
    pub bytes: Vec<u8>,
}

impl Reader {
    /// What the reader creates belongs to the projects user, never to root, which pupitred runs as.
    fn work(&self) -> (String, String) {
        let owner = self.options.tmux.user.clone();

        (user::home(&owner), owner)
    }

    pub fn list_files(&self, wanted: &str) -> Result<FileList> {
        let relative = work_path(wanted)?;
        let folder = self.node(&relative)?;

        if folder.kind != NODE_DIR {
            return Err(bad(t!("files.notFolder", &relative), t!("files.notFolder.fix")));
        }

        let (root, _) = self.work();

        let mut listed = self.ctx().sys().list_in(&root, &relative).map_err(|error| refuse(&relative, &error))?;
        listed.sort_by(|a, b| a.name.cmp(&b.name));

        let kept = listed.len().min(FILE_LIST_LIMIT);

        let entries = listed[..kept]
            .iter()
            .map(|node| FileEntry {
                name: node.name.clone(),
                kind: node.kind.to_string(),
                size_bytes: node.size_bytes,
                modified_at: modified(node),
                mode: octal(node.mode),
            })
            .collect();

        Ok(FileList { path: relative, entries: Some(entries), truncated: listed.len() > kept })
    }

    pub fn stat_file(&self, wanted: &str, hash: bool) -> Result<FileStat> {
        let relative = work_path(wanted)?;
        let node = self.node(&relative)?;

        let mut stat = FileStat {
            path: relative.clone(),
            kind: node.kind.to_string(),
            size_bytes: node.size_bytes,
            modified_at: modified(&node),
            mode: octal(node.mode),
            ..FileStat::default()
        };

        if node.kind == NODE_DIR {
            return Ok(stat);
        }

        if !hash {
            stat.media_type = self.sniff(&relative, &node);

            return Ok(stat);
        }

        if node.size_bytes > FILE_IMAGE_MAX_BYTES {
            return Err(too_large(node.size_bytes, FILE_IMAGE_MAX_BYTES));
        }

        let content = self.contents(&relative)?;

        stat.media_type = media_type_of(&relative, &content);
        stat.sha256 = digest_of(&content);

        Ok(stat)
    }

    pub fn read_file(&self, wanted: &str) -> Result<FileContent> {
        let relative = work_path(wanted)?;
        let node = self.node(&relative)?;

        if node.kind == NODE_DIR {
            return Err(bad(t!("files.notFile", &relative), t!("files.notFile.fix")));
        }

        // Weighed on the stat before reading, so what would monopolise the channel never reaches memory.
        let limit = read_limit(&relative);
        if node.size_bytes > limit {
            return Err(too_large(node.size_bytes, limit));
        }

        let content = self.contents(&relative)?;

        let media_type = media_type_of(&relative, &content);
        if media_type.is_empty() {
            return Err(bad(t!("files.unsupported", &relative), t!("files.unsupported.fix")));
        }

        Ok(FileContent { path: relative, media_type, size_bytes: content.len() as i64, digest: digest_of(&content), bytes: content })
    }

    pub fn write_file(&self, wanted: &str, encoded: &str, digest: &str) -> Result<FileWritten> {
        let relative = work_path(wanted)?;

        // Go's decoder skips the line breaks a wrapped encoding carries.
        let unwrapped: String = encoded.chars().filter(|character| !matches!(character, '\r' | '\n')).collect();
        let Ok(content) = STANDARD.decode(unwrapped) else {
            return Err(bad(t!("files.write.content"), t!("files.write.content.fix")));
        };

        if content.len() > FILE_WRITE_MAX_BYTES {
            return Err(bad(t!("files.write.tooLarge", content.len(), FILE_WRITE_MAX_BYTES), t!("files.write.tooLarge.fix")));
        }

        self.writable(&relative, digest)?;

        let (root, owner) = self.work();

        if let Err(error) = self.ctx().sys().write_file_in(&root, &relative, &owner, &content) {
            return Err(bad(t!("files.write.failed", error.to_string()), String::new()));
        }

        Ok(FileWritten { path: relative, size_bytes: content.len() as i64, sha256: digest_of(&content) })
    }

    /// The file must still be the version the write started from, or an agent's edit in between would be lost.
    fn writable(&self, relative: &str, digest: &str) -> Result<()> {
        let Some(node) = self.lookup(relative)? else {
            if digest.is_empty() {
                return Ok(());
            }

            return Err(bad(t!("files.missing", relative), t!("files.missing.fix")));
        };

        if node.kind == NODE_DIR {
            return Err(bad(t!("files.notFile", relative), t!("files.notFile.fix")));
        }

        if digest.is_empty() {
            return Err(bad(t!("files.write.exists", relative), t!("files.write.exists.fix")));
        }

        if node.size_bytes > FILE_IMAGE_MAX_BYTES {
            return Err(too_large(node.size_bytes, FILE_IMAGE_MAX_BYTES));
        }

        if digest_of(&self.contents(relative)?) != digest {
            return Err(bad(t!("files.write.changed", relative), t!("files.write.changed.fix")));
        }

        Ok(())
    }

    pub fn make_folder(&self, wanted: &str) -> Result<FilePath> {
        let relative = work_path(wanted)?;

        if let Some(node) = self.lookup(&relative)? {
            if node.kind != NODE_DIR {
                return Err(bad(t!("files.mkdir.taken", &relative), t!("files.mkdir.taken.fix")));
            }

            return Ok(FilePath { path: relative });
        }

        let (root, owner) = self.work();

        if let Err(error) = self.ctx().sys().mkdir_in(&root, &relative, &owner) {
            return Err(bad(t!("files.mkdir.failed", error.to_string()), String::new()));
        }

        Ok(FilePath { path: relative })
    }

    pub fn move_file(&self, wanted: &str, to: &str) -> Result<FilePath> {
        let from = work_path(wanted)?;
        let to = work_path(to)?;

        self.node(&from)?;

        if self.lookup(&to)?.is_some() {
            return Err(bad(t!("files.rename.taken", &to), t!("files.rename.taken.fix")));
        }

        let (root, _) = self.work();

        if let Err(error) = self.ctx().sys().rename_in(&root, &from, &to) {
            return Err(bad(t!("files.rename.failed", error.to_string()), String::new()));
        }

        Ok(FilePath { path: to })
    }

    pub fn remove_file(&self, wanted: &str, recursive: bool) -> Result<FileRemoved> {
        let relative = work_path(wanted)?;
        let node = self.node(&relative)?;

        let held = if node.kind == NODE_DIR { self.entries_below(&relative) } else { 0 };

        if held > 0 && !recursive {
            return Err(bad(t!("files.remove.notEmpty", &relative, held), t!("files.remove.notEmpty.fix")));
        }

        let (root, _) = self.work();

        if let Err(error) = self.ctx().sys().remove_in(&root, &relative, recursive) {
            return Err(bad(t!("files.remove.failed", error.to_string()), String::new()));
        }

        Ok(FileRemoved { path: relative, removed: held + 1 })
    }

    fn entries_below(&self, relative: &str) -> i64 {
        let (root, _) = self.work();

        let Ok(listed) = self.ctx().sys().list_in(&root, relative) else {
            return 0;
        };

        let below: i64 = listed
            .iter()
            .filter(|node| node.kind == NODE_DIR)
            .map(|node| self.entries_below(&sys::path::join(&[relative, &node.name])))
            .sum();

        listed.len() as i64 + below
    }

    fn node(&self, relative: &str) -> Result<Node> {
        self.lookup(relative)?.ok_or_else(|| bad(t!("files.missing", relative), t!("files.missing.fix")))
    }

    fn lookup(&self, relative: &str) -> Result<Option<Node>> {
        let (root, _) = self.work();

        match self.ctx().sys().stat_in(&root, relative) {
            Ok(node) => Ok(Some(node)),
            Err(error) if error.is_not_exist() => Ok(None),
            Err(error) => Err(refuse(relative, &error)),
        }
    }

    fn contents(&self, relative: &str) -> Result<Vec<u8>> {
        let (root, _) = self.work();

        self.ctx().sys().read_file_in(&root, relative).map_err(|error| refuse(relative, &error))
    }

    fn sniff(&self, relative: &str, node: &Node) -> String {
        let image = image_media_type(relative);
        if !image.is_empty() {
            return image.to_string();
        }

        if node.size_bytes > FILE_TEXT_MAX_BYTES {
            return String::new();
        }

        self.contents(relative).map(|content| media_type_of(relative, &content)).unwrap_or_default()
    }
}

/// FILE_CHUNK_BYTES is a multiple of three, so base64 pads only the last chunk and the concatenation decodes too.
pub fn chunk_file(content: &[u8]) -> Vec<String> {
    content.chunks(FILE_CHUNK_BYTES).map(|chunk| STANDARD.encode(chunk)).collect()
}

fn image_media_type(name: &str) -> &'static str {
    let base = sys::path::base(name);
    let extension = base.rfind('.').map_or("", |at| &base[at..]).to_lowercase();

    IMAGE_MEDIA_TYPES.iter().find(|(known, _)| *known == extension).map_or("", |(_, media_type)| media_type)
}

fn media_type_of(relative: &str, content: &[u8]) -> String {
    let image = image_media_type(relative);
    if !image.is_empty() {
        return image.to_string();
    }

    if !content.contains(&0) && std::str::from_utf8(content).is_ok() {
        return MEDIA_TYPE_TEXT.to_string();
    }

    String::new()
}

fn read_limit(relative: &str) -> i64 {
    if image_media_type(relative).is_empty() { FILE_TEXT_MAX_BYTES } else { FILE_IMAGE_MAX_BYTES }
}

fn digest_of(content: &[u8]) -> String {
    Sha256::digest(content).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn modified(node: &Node) -> String {
    gocompat::time::rfc3339(node.modified_at.to_offset(UtcOffset::UTC))
}

fn octal(mode: u32) -> String {
    format!("{:04o}", mode & 0o777)
}

fn too_large(size: i64, limit: i64) -> modules::Error {
    bad(t!("files.tooLarge", size, limit), t!("files.tooLarge.fix"))
}

fn work_path(wanted: &str) -> Result<String> {
    if wanted.contains(['\0', '\n', '\r']) {
        return Err(bad(t!("files.path.unreadable"), t!("files.path.unreadable.fix")));
    }

    if wanted.starts_with('/') {
        return Err(bad(t!("files.path.absolute", wanted), t!("files.path.absolute.fix")));
    }

    if wanted.split('/').any(|segment| segment == "..") {
        return Err(bad(t!("files.path.outside", wanted), t!("files.path.outside.fix")));
    }

    Ok(sys::path::clean(&format!("/{wanted}")).trim_start_matches('/').to_string())
}

/// A refusal is the request being wrong; any unrecognised one means the root does not contain the path.
fn refuse(relative: &str, error: &sys::Error) -> modules::Error {
    if error.is_not_exist() {
        return bad(t!("files.missing", relative), t!("files.missing.fix"));
    }

    if matches!(error.errno(), Some(EPERM | EACCES)) {
        return bad(t!("files.unreadable", relative), String::new());
    }

    if error.is(Sentinel::NotRegular) {
        return bad(t!("files.special", relative), String::new());
    }

    bad(t!("files.path.outside", relative), t!("files.path.outside.fix"))
}
