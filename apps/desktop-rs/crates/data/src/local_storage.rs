use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use crate::leveldb::read_leveldb;

const UTF16: u8 = 0;
const LATIN1: u8 = 1;

/// The packaged renderer loads from `file://`; a dev renderer from `http://localhost:<port>`.
pub const PACKAGED_ORIGIN: &str = "file://";

/// What the renderer kept in `localStorage`, read from Chromium's LevelDB files without opening the database.
#[derive(Debug, Default, PartialEq)]
pub struct LocalStorage {
    pub values: BTreeMap<String, String>,
    /// Table files that could not be parsed: a key missing from `values` may live there.
    pub unreadable: Vec<String>,
}

/// Chromium prefixes each string with its encoding: 0 for UTF-16LE, 1 for Latin-1.
fn decode(encoded: &[u8]) -> Option<String> {
    let (&format, body) = encoded.split_first()?;

    match format {
        LATIN1 => Some(body.iter().map(|byte| char::from(*byte)).collect()),
        UTF16 if body.len() % 2 == 0 => {
            let units: Vec<u16> = body
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();

            String::from_utf16(&units).ok()
        }
        _ => None,
    }
}

/// `_<origin>\0<encoded key>`.
fn entry_key(raw: &[u8]) -> Option<(String, String)> {
    let rest = raw.strip_prefix(b"_")?;
    let split = rest.iter().position(|byte| *byte == 0)?;
    let origin = String::from_utf8(rest[..split].to_vec()).ok()?;

    Some((origin, decode(&rest[split + 1..])?))
}

/// One value per key: the packaged origin's when it has one, else the first other origin's.
pub fn read_local_storage(dir: &Path) -> io::Result<LocalStorage> {
    let database = read_leveldb(dir)?;
    let mut values: BTreeMap<String, (bool, String)> = BTreeMap::new();

    for (raw_key, raw_value) in &database.entries {
        let (Some((origin, key)), Some(value)) = (entry_key(raw_key), decode(raw_value)) else {
            continue;
        };

        let packaged = origin == PACKAGED_ORIGIN;
        let held_packaged = values.get(&key).map(|(held, _)| *held);

        if held_packaged.is_none() || (packaged && held_packaged == Some(false)) {
            values.insert(key, (packaged, value));
        }
    }

    Ok(LocalStorage {
        values: values
            .into_iter()
            .map(|(key, (_, value))| (key, value))
            .collect(),
        unreadable: database.unreadable,
    })
}
