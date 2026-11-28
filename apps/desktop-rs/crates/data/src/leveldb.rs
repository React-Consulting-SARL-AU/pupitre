use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use crate::snappy;

const BLOCK_SIZE: usize = 32_768;
const HEADER_SIZE: usize = 7;
const BATCH_HEADER_SIZE: usize = 12;

const FULL: u8 = 1;
const FIRST: u8 = 2;
const MIDDLE: u8 = 3;
const LAST: u8 = 4;

const TAG_DELETE: u8 = 0;
const TAG_PUT: u8 = 1;

const FOOTER_SIZE: usize = 48;
const MAGIC: u64 = 0xdb47_7524_8b80_fb57;
const TRAILER_SIZE: usize = 5;
const UNCOMPRESSED: u8 = 0;
const SNAPPY: u8 = 1;
const INTERNAL_TAG_SIZE: usize = 8;
const RESTART_SIZE: usize = 4;

/// The live keys of a LevelDB folder, read from its files only: never opened, locked or written.
#[derive(Debug, Default, PartialEq)]
pub struct LevelDb {
    pub entries: BTreeMap<Vec<u8>, Vec<u8>>,
    /// Table files this reader could not parse; their keys may be missing.
    pub unreadable: Vec<String>,
}

pub(crate) fn varint(bytes: &[u8], at: &mut usize) -> Option<usize> {
    let mut value = 0usize;

    for shift in (0..64).step_by(7) {
        let byte = *bytes.get(*at)?;
        *at += 1;
        value |= usize::from(byte & 0x7f) << shift;

        if byte & 0x80 == 0 {
            return Some(value);
        }
    }

    None
}

fn slice<'a>(bytes: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let length = varint(bytes, at)?;
    let found = bytes.get(*at..at.checked_add(length)?)?;
    *at += length;

    Some(found)
}

/// The newest write per key wins, whichever file holds it; a deletion is a write too.
#[derive(Default)]
struct Merge(BTreeMap<Vec<u8>, (u64, Option<Vec<u8>>)>);

impl Merge {
    fn write(&mut self, key: &[u8], sequence: u64, value: Option<&[u8]>) {
        let newer = self.0.get(key).is_none_or(|(held, _)| sequence >= *held);

        if newer {
            self.0
                .insert(key.to_vec(), (sequence, value.map(<[u8]>::to_vec)));
        }
    }
}

/// Reassembles the log's fragmented records into whole write batches; a torn tail is dropped, as LevelDB does.
fn batches(log: &[u8]) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut at = 0;

    while at + HEADER_SIZE <= log.len() {
        let left_in_block = BLOCK_SIZE - at % BLOCK_SIZE;

        if left_in_block < HEADER_SIZE {
            at += left_in_block;
            continue;
        }

        let length = usize::from(u16::from_le_bytes([log[at + 4], log[at + 5]]));
        let kind = log[at + 6];
        let start = at + HEADER_SIZE;
        let Some(fragment) = log.get(start..start + length) else {
            break;
        };

        match kind {
            FULL => found.push(fragment.to_vec()),
            FIRST => pending = fragment.to_vec(),
            MIDDLE => pending.extend_from_slice(fragment),
            LAST => {
                pending.extend_from_slice(fragment);
                found.push(std::mem::take(&mut pending));
            }
            _ => {
                at += left_in_block;
                continue;
            }
        }

        at = start + length;
    }

    found
}

fn apply_batch(batch: &[u8], merge: &mut Merge) {
    let Some(header) = batch.get(..8) else {
        return;
    };
    let mut sequence = u64::from_le_bytes(header.try_into().unwrap_or_default());
    let mut at = BATCH_HEADER_SIZE;

    while at < batch.len() {
        let tag = batch[at];
        at += 1;

        let Some(key) = slice(batch, &mut at) else {
            return;
        };

        match tag {
            TAG_PUT => {
                let Some(value) = slice(batch, &mut at) else {
                    return;
                };
                merge.write(key, sequence, Some(value));
            }
            TAG_DELETE => merge.write(key, sequence, None),
            _ => return,
        }

        sequence += 1;
    }
}

struct Handle {
    offset: usize,
    size: usize,
}

impl Handle {
    fn read(bytes: &[u8], at: &mut usize) -> Option<Self> {
        Some(Self {
            offset: varint(bytes, at)?,
            size: varint(bytes, at)?,
        })
    }
}

fn block(table: &[u8], handle: &Handle) -> Option<Vec<u8>> {
    let end = handle.offset.checked_add(handle.size)?;
    let data = table.get(handle.offset..end)?;
    let trailer = table.get(end..end + TRAILER_SIZE)?;

    match trailer[0] {
        UNCOMPRESSED => Some(data.to_vec()),
        SNAPPY => snappy::decompress(data),
        _ => None,
    }
}

/// A block's prefix-compressed entries, restart points ignored: every entry is read in order.
fn block_entries(block: &[u8]) -> Option<Vec<(Vec<u8>, &[u8])>> {
    let count_at = block.len().checked_sub(RESTART_SIZE)?;
    let restarts = u32::from_le_bytes(block[count_at..].try_into().ok()?);
    let limit = count_at.checked_sub(usize::try_from(restarts).ok()? * RESTART_SIZE)?;

    let mut found = Vec::new();
    let mut key: Vec<u8> = Vec::new();
    let mut at = 0;

    while at < limit {
        let shared = varint(block, &mut at)?;
        let unshared = varint(block, &mut at)?;
        let value_length = varint(block, &mut at)?;

        key.truncate(shared);
        key.extend_from_slice(block.get(at..at + unshared)?);
        at += unshared;

        let value = block.get(at..at + value_length)?;
        at += value_length;

        found.push((key.clone(), value));
    }

    Some(found)
}

fn apply_table(table: &[u8], merge: &mut Merge) -> Option<()> {
    let footer = table.get(table.len().checked_sub(FOOTER_SIZE)?..)?;

    if u64::from_le_bytes(footer[FOOTER_SIZE - 8..].try_into().ok()?) != MAGIC {
        return None;
    }

    let mut at = 0;
    Handle::read(footer, &mut at)?;
    let index = block(table, &Handle::read(footer, &mut at)?)?;

    for (_, value) in block_entries(&index)? {
        let data = block(table, &Handle::read(value, &mut 0)?)?;

        for (internal, value) in block_entries(&data)? {
            let split = internal.len().checked_sub(INTERNAL_TAG_SIZE)?;
            let tag = u64::from_le_bytes(internal[split..].try_into().ok()?);
            let kind = u8::try_from(tag & 0xff).ok()?;

            merge.write(
                &internal[..split],
                tag >> 8,
                (kind == TAG_PUT).then_some(value),
            );
        }
    }

    Some(())
}

fn numbered(name: &str, extension: &str) -> bool {
    name.strip_suffix(extension)
        .is_some_and(|number| number.parse::<u64>().is_ok())
}

pub fn read_leveldb(dir: &Path) -> io::Result<LevelDb> {
    let mut names: Vec<String> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();

    let mut merge = Merge::default();
    let mut unreadable = Vec::new();

    for name in &names {
        if (numbered(name, ".ldb") || numbered(name, ".sst"))
            && apply_table(&fs::read(dir.join(name))?, &mut merge).is_none()
        {
            unreadable.push(name.clone());
        }
    }

    for name in names.iter().filter(|name| numbered(name, ".log")) {
        for batch in batches(&fs::read(dir.join(name))?) {
            apply_batch(&batch, &mut merge);
        }
    }

    let entries = merge
        .0
        .into_iter()
        .filter_map(|(key, (_, value))| Some((key, value?)))
        .collect();

    Ok(LevelDb {
        entries,
        unreadable,
    })
}
