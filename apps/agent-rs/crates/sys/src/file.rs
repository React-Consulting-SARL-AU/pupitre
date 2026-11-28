use crate::real::path::{base, dir, join};
use crate::{Context, Entry, KEEP_MODE, Result};

pub fn read(ctx: &dyn Context, path: &str) -> Result<Vec<u8>> {
    ctx.sys().read_file(path)
}

pub fn tail(ctx: &dyn Context, path: &str, max: i64) -> Result<Vec<u8>> {
    if let Some(ranged) = ctx.sys().ranged() {
        return ranged.read_tail(path, max);
    }

    let raw = ctx.sys().read_file(path)?;
    let size = raw.len() as i64;

    if size > max {
        return Ok(raw[(size - max).clamp(0, size) as usize..].to_vec());
    }

    Ok(raw)
}

/// A file shorter than offset shrank under the reader and is returned whole.
pub fn from(ctx: &dyn Context, path: &str, offset: i64) -> Result<Vec<u8>> {
    if let Some(ranged) = ctx.sys().ranged() {
        return ranged.read_from(path, offset);
    }

    let raw = ctx.sys().read_file(path)?;
    let offset = if offset > raw.len() as i64 { 0 } else { offset.max(0) };

    Ok(raw[offset as usize..].to_vec())
}

pub fn exists(ctx: &dyn Context, path: &str) -> bool {
    matches!(ctx.sys().exists(path), Ok(true))
}

pub fn list(ctx: &dyn Context, path: &str) -> Result<Vec<Entry>> {
    ctx.sys().read_dir(path)
}

pub fn same(ctx: &dyn Context, path: &str, content: &[u8]) -> bool {
    matches!(ctx.sys().read_file(path), Ok(current) if current == content)
}

/// A file an older agent left too readable is not yet the file this one writes.
pub fn same_at(ctx: &dyn Context, path: &str, content: &[u8], mode: u32) -> bool {
    if !same(ctx, path, content) {
        return false;
    }

    matches!(ctx.sys().stat_in(&dir(path), &base(path)), Ok(node) if node.mode & 0o777 == mode & 0o777)
}

pub fn write_atomic(ctx: &dyn Context, path: &str, content: &[u8], mode: u32) -> Result<()> {
    ctx.log(&format!("write {path} ({mode:o})"));

    ctx.sys().write_file(path, content, mode)
}

pub fn append(ctx: &dyn Context, path: &str, content: &[u8], owner: &str) -> Result<()> {
    ctx.log(&format!("append to {path}"));

    ctx.sys().append_file(path, content, owner)
}

pub fn ensure_line(ctx: &dyn Context, path: &str, line: &str) -> Result<bool> {
    let current = match ctx.sys().read_file(path) {
        Ok(current) => current,
        Err(err) if err.is_not_exist() => Vec::new(),
        Err(err) => return Err(err),
    };

    if String::from_utf8_lossy(&current).split('\n').any(|existing| existing.trim() == line.trim()) {
        return Ok(false);
    }

    let mut updated = current;
    if !updated.is_empty() && !updated.ends_with(b"\n") {
        updated.push(b'\n');
    }

    updated.extend_from_slice(line.as_bytes());
    updated.push(b'\n');

    ctx.log(&format!("append to {path}"));

    ctx.sys().write_file(path, &updated, KEEP_MODE).map(|()| true)
}

pub fn chown(ctx: &dyn Context, path: &str, owner: &str, group: &str) -> Result<()> {
    ctx.log(&format!("chown {owner}:{group} {path}"));

    ctx.sys().chown(path, owner, group)
}

pub fn owner(ctx: &dyn Context, path: &str) -> Result<String> {
    ctx.sys().owner(path)
}

/// Every folder made on the way goes to owner: a root-made folder in a user's home locks them out of all under it.
pub fn mkdir_owned(ctx: &dyn Context, path: &str, owner: &str, group: &str, mode: u32) -> Result<()> {
    let mut created = Vec::new();
    let mut at = path.to_string();

    while at != "/" && at != "." && !exists(ctx, &at) {
        let parent = dir(&at);
        created.push(at);
        at = parent;
    }

    if created.is_empty() {
        return Ok(());
    }

    ctx.log(&format!("mkdir {path} ({mode:o})"));

    ctx.sys().mkdir_all(path, mode)?;

    for made in &created {
        chown(ctx, made, owner, group)?;
    }

    Ok(())
}

/// Also gives back, contents included, a folder an earlier run left to root.
pub fn ensure_owned(ctx: &dyn Context, path: &str, owner: &str, group: &str, mode: u32) -> Result<bool> {
    if !exists(ctx, path) {
        return mkdir_owned(ctx, path, owner, group, mode).map(|()| true);
    }

    if self::owner(ctx, path)? == owner {
        return Ok(false);
    }

    chown_all(ctx, path, owner, group).map(|()| true)
}

/// Never follows a symlink: the link itself changes hands, what it points at does not.
pub fn chown_all(ctx: &dyn Context, path: &str, owner: &str, group: &str) -> Result<()> {
    chown(ctx, path, owner, group)?;

    for entry in ctx.sys().read_dir(path)? {
        let child = join(&[path, &entry.name]);

        if entry.dir {
            chown_all(ctx, &child, owner, group)?;
        } else {
            chown(ctx, &child, owner, group)?;
        }
    }

    Ok(())
}

pub fn remove(ctx: &dyn Context, path: &str) -> Result<bool> {
    if !exists(ctx, path) {
        return Ok(false);
    }

    ctx.log(&format!("remove {path}"));

    ctx.sys().remove(path).map(|()| true)
}

/// A block edits a file that is someone else's: it keeps its mode, and a link at its name is followed only within its folder.
pub fn ensure_block(ctx: &dyn Context, path: &str, name: &str, content: &[u8]) -> Result<bool> {
    let current = match owned_by_someone_else(ctx, path) {
        Ok(current) => current,
        Err(err) if err.is_not_exist() => Vec::new(),
        Err(err) => return Err(err),
    };

    let updated = with_block(&current, name, content);
    if updated == current {
        return Ok(false);
    }

    ctx.log(&format!("write block {name} in {path}"));

    ctx.sys().write_file(path, &updated, KEEP_MODE).map(|()| true)
}

fn owned_by_someone_else(ctx: &dyn Context, path: &str) -> Result<Vec<u8>> {
    ctx.sys().read_file_in(&dir(path), &base(path))
}

pub fn read_block(ctx: &dyn Context, path: &str, name: &str) -> Option<Vec<u8>> {
    block_of(&owned_by_someone_else(ctx, path).ok()?, name)
}

pub fn block_of(current: &[u8], name: &str) -> Option<Vec<u8>> {
    let (start, end) = markers(name);
    let from = find(current, &start)?;
    let to = find(current, &end)?;

    if to < from + start.len() {
        return None;
    }

    Some(current[from + start.len()..to].to_vec())
}

pub fn with_block(current: &[u8], name: &str, content: &[u8]) -> Vec<u8> {
    let (start, end) = markers(name);

    let mut block = start.clone();
    block.extend_from_slice(content);
    if !content.ends_with(b"\n") {
        block.push(b'\n');
    }

    block.extend_from_slice(&end);

    if let (Some(from), Some(to)) = (find(current, &start), find(current, &end))
        && to > from
    {
        return [&current[..from], &block, &current[to + end.len()..]].concat();
    }

    let mut updated = current.to_vec();
    if !updated.is_empty() && !updated.ends_with(b"\n") {
        updated.push(b'\n');
    }

    updated.extend_from_slice(&block);

    updated
}

pub fn has_block(ctx: &dyn Context, path: &str, name: &str) -> bool {
    let (start, end) = markers(name);

    matches!(owned_by_someone_else(ctx, path), Ok(current) if find(&current, &start).is_some() && find(&current, &end).is_some())
}

pub fn remove_block(ctx: &dyn Context, path: &str, name: &str) -> Result<bool> {
    let current = match owned_by_someone_else(ctx, path) {
        Ok(current) => current,
        Err(err) if err.is_not_exist() => return Ok(false),
        Err(err) => return Err(err),
    };

    let (start, end) = markers(name);
    let (Some(from), Some(to)) = (find(&current, &start), find(&current, &end)) else {
        return Ok(false);
    };

    if to < from {
        return Ok(false);
    }

    ctx.log(&format!("remove block {name} from {path}"));

    let updated = [&current[..from], &current[to + end.len()..]].concat();

    ctx.sys().write_file(path, &updated, KEEP_MODE).map(|()| true)
}

/// Both markers with their line ending, as a block is only ever matched whole-line.
fn markers(name: &str) -> (Vec<u8>, Vec<u8>) {
    (format!("# >>> pupitre {name} >>>\n").into_bytes(), format!("# <<< pupitre {name} <<<\n").into_bytes())
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

#[cfg(test)]
mod tests;
