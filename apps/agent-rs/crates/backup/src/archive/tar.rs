use std::collections::BTreeMap;
use std::io::{self, Write};

const BLOCK: usize = 512;
const NAME_SIZE: usize = 100;
const PREFIX_SIZE: usize = 155;

pub(crate) const TYPE_REG: u8 = b'0';
pub(crate) const TYPE_SYMLINK: u8 = b'2';
pub(crate) const TYPE_DIR: u8 = b'5';
const TYPE_PAX: u8 = b'x';

/// What archive/tar's Writer is handed: owners are always left empty, times always whole seconds.
pub(crate) struct Header<'a> {
    pub(crate) name: &'a [u8],
    pub(crate) typeflag: u8,
    pub(crate) mode: i64,
    pub(crate) size: i64,
    pub(crate) mtime: i64,
    pub(crate) linkname: &'a [u8],
}

/// Headers written as Go's Writer does with no format asked: USTAR when it fits, PAX records otherwise.
pub(crate) fn write_header(out: &mut dyn Write, header: &Header<'_>) -> io::Result<()> {
    let mut records = BTreeMap::new();
    let mut ustar = true;

    if !is_ascii(header.name) || header.name.len() > NAME_SIZE {
        ustar &= split_ustar_path(header.name).is_some();
        records.insert("path", header.name.to_vec());
    }

    if !is_ascii(header.linkname) || header.linkname.len() > NAME_SIZE {
        ustar = false;
        records.insert("linkpath", header.linkname.to_vec());
    }

    if !fits_in_octal(12, header.size) {
        ustar = false;
        records.insert("size", header.size.to_string().into_bytes());
    }

    if !fits_in_octal(12, header.mtime) {
        ustar = false;
        records.insert("mtime", header.mtime.to_string().into_bytes());
    }

    if ustar {
        let (prefix, name) = split_ustar_path(header.name).unwrap_or((&[], header.name));
        let mut block = template(header, name, header.linkname);
        put_string(&mut block[345..500], prefix);

        return out.write_all(&seal_block(block));
    }

    let mut data = Vec::new();
    for (key, value) in &records {
        data.extend_from_slice(&pax_record(key, value));
    }

    let (dir, file) = split(header.name);
    let extended = join(&[dir, b"PaxHeaders.0", file]);
    write_raw_file(out, &extended, &data, TYPE_PAX)?;

    let block = template(header, &to_ascii(header.name), &to_ascii(header.linkname));
    out.write_all(&seal_block(block))
}

pub(crate) fn pad(out: &mut dyn Write, size: i64) -> io::Result<()> {
    let padding = (size as usize).wrapping_neg() & (BLOCK - 1);

    out.write_all(&[0; BLOCK][..padding])
}

pub(crate) fn finish(out: &mut dyn Write) -> io::Result<()> {
    out.write_all(&[0; 2 * BLOCK])
}

fn template(header: &Header<'_>, name: &[u8], linkname: &[u8]) -> [u8; BLOCK] {
    let mut block = [0; BLOCK];

    block[156] = header.typeflag;
    put_string(&mut block[0..100], name);
    put_string(&mut block[157..257], linkname);
    put_octal(&mut block[100..108], header.mode);
    put_octal(&mut block[108..116], 0);
    put_octal(&mut block[116..124], 0);
    put_octal(&mut block[124..136], header.size);
    put_octal(&mut block[136..148], header.mtime);
    put_octal(&mut block[329..337], 0);
    put_octal(&mut block[337..345], 0);

    block
}

fn write_raw_file(out: &mut dyn Write, name: &[u8], data: &[u8], flag: u8) -> io::Result<()> {
    let mut name = to_ascii(name);
    name.truncate(NAME_SIZE);
    while name.last() == Some(&b'/') {
        name.pop();
    }

    let mut block = [0; BLOCK];
    block[156] = flag;
    put_string(&mut block[0..100], &name);
    put_octal(&mut block[100..108], 0);
    put_octal(&mut block[108..116], 0);
    put_octal(&mut block[116..124], 0);
    put_octal(&mut block[124..136], data.len() as i64);
    put_octal(&mut block[136..148], 0);

    out.write_all(&seal_block(block))?;
    out.write_all(data)?;

    pad(out, data.len() as i64)
}

/// The USTAR magic, then the checksum: six octal digits, a NUL and a space.
fn seal_block(mut block: [u8; BLOCK]) -> [u8; BLOCK] {
    block[257..263].copy_from_slice(b"ustar\0");
    block[263..265].copy_from_slice(b"00");

    let checksum: i64 =
        block.iter().enumerate().map(|(at, byte)| if (148..156).contains(&at) { i64::from(b' ') } else { i64::from(*byte) }).sum();
    put_octal(&mut block[148..155], checksum);
    block[155] = b' ';

    block
}

fn put_string(field: &mut [u8], value: &[u8]) {
    let copied = value.len().min(field.len());
    field[..copied].copy_from_slice(&value[..copied]);

    if value.len() < field.len() {
        field[value.len()] = 0;
    }

    if value.len() > field.len() && field[field.len() - 1] == b'/' {
        let kept = value[..field.len() - 1].iter().rposition(|byte| *byte != b'/').map_or(0, |at| at + 1);
        field[kept] = 0;
    }
}

fn put_octal(field: &mut [u8], value: i64) {
    let value = if fits_in_octal(field.len(), value) { value } else { 0 };
    let digits = format!("{value:o}");
    let padded = format!("{}{digits}", "0".repeat(field.len().saturating_sub(digits.len() + 1)));

    put_string(field, padded.as_bytes());
}

fn fits_in_octal(size: usize, value: i64) -> bool {
    value >= 0 && (size >= 22 || value < 1 << ((size - 1) * 3))
}

fn is_ascii(value: &[u8]) -> bool {
    value.iter().all(|byte| *byte != 0 && *byte < 0x80)
}

fn to_ascii(value: &[u8]) -> Vec<u8> {
    value.iter().copied().filter(|byte| *byte != 0 && *byte < 0x80).collect()
}

fn split_ustar_path(name: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut length = name.len();

    if length <= NAME_SIZE || !is_ascii(name) {
        return None;
    }

    if length > PREFIX_SIZE + 1 {
        length = PREFIX_SIZE + 1;
    } else if name[length - 1] == b'/' {
        length -= 1;
    }

    let at = name[..length].iter().rposition(|byte| *byte == b'/')?;
    let suffix = &name[at + 1..];

    (at > 0 && !suffix.is_empty() && suffix.len() <= NAME_SIZE && at <= PREFIX_SIZE).then(|| (&name[..at], suffix))
}

fn pax_record(key: &str, value: &[u8]) -> Vec<u8> {
    let body = key.len() + value.len() + 3;
    let mut size = body + body.to_string().len();

    if size.to_string().len() + body != size {
        size = size.to_string().len() + body;
    }

    let mut record = format!("{size} {key}=").into_bytes();
    record.extend_from_slice(value);
    record.push(b'\n');

    record
}

/// path.Split: everything up to the last slash, and what follows.
fn split(name: &[u8]) -> (&[u8], &[u8]) {
    match name.iter().rposition(|byte| *byte == b'/') {
        Some(at) => name.split_at(at + 1),
        None => (&[], name),
    }
}

/// path.Join: the non-empty elements, slash-separated, then cleaned.
fn join(elements: &[&[u8]]) -> Vec<u8> {
    let kept: Vec<&[u8]> = elements.iter().copied().filter(|element| !element.is_empty()).collect();

    crate::archive::clean_bytes(&kept.join(&b'/'))
}

#[cfg(test)]
mod tests;
