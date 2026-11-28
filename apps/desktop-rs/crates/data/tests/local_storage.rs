#![allow(clippy::unwrap_used)]

use std::fs;

use pupitre_data::local_storage::read_local_storage;

const BLOCK: usize = 32_768;

enum Op<'a> {
    Put(&'a [u8], &'a [u8]),
    Delete(&'a [u8]),
}

fn varint(mut value: usize, out: &mut Vec<u8>) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn batch(sequence: u64, ops: &[Op]) -> Vec<u8> {
    let mut out = sequence.to_le_bytes().to_vec();
    out.extend_from_slice(&(ops.len() as u32).to_le_bytes());

    for op in ops {
        match op {
            Op::Put(key, value) => {
                out.push(1);
                varint(key.len(), &mut out);
                out.extend_from_slice(key);
                varint(value.len(), &mut out);
                out.extend_from_slice(value);
            }
            Op::Delete(key) => {
                out.push(0);
                varint(key.len(), &mut out);
                out.extend_from_slice(key);
            }
        }
    }

    out
}

fn log(batches: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();

    for record in batches {
        let mut rest = record.as_slice();
        let mut first = true;

        loop {
            let left = BLOCK - out.len() % BLOCK;

            if left < 7 {
                out.resize(out.len() + left, 0);
                continue;
            }

            let room = left - 7;
            let take = rest.len().min(room);
            let last = take == rest.len();
            let kind = match (first, last) {
                (true, true) => 1,
                (true, false) => 2,
                (false, false) => 3,
                (false, true) => 4,
            };

            out.extend_from_slice(&[0, 0, 0, 0]);
            out.extend_from_slice(&(take as u16).to_le_bytes());
            out.push(kind);
            out.extend_from_slice(&rest[..take]);

            rest = &rest[take..];
            first = false;

            if last {
                break;
            }
        }
    }

    out
}

fn key(origin: &str, name: &str) -> Vec<u8> {
    [b"_", origin.as_bytes(), b"\0\x01", name.as_bytes()].concat()
}

fn latin1(text: &str) -> Vec<u8> {
    [b"\x01", text.as_bytes()].concat()
}

fn utf16(text: &str) -> Vec<u8> {
    let mut out = vec![0u8];

    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }

    out
}

#[test]
fn reads_the_renderers_keys_across_logs_with_the_latest_write_winning() {
    let dir = tempfile::tempdir().unwrap();
    let navigation = key("file://", "pupitre.navigation.v1");
    let theme = key("file://", "pupitre.theme");
    let sidebar = key("file://", "pupitre.sidebar.more");
    let large = "x".repeat(40_000);

    fs::write(
        dir.path().join("000003.log"),
        log(&[
            batch(
                1,
                &[
                    Op::Put(b"META:file://", b"\x08\x01"),
                    Op::Put(&navigation, &latin1("{\"view\":\"home\"}")),
                ],
            ),
            batch(3, &[Op::Put(&sidebar, &latin1(&large))]),
        ]),
    )
    .unwrap();
    fs::write(
        dir.path().join("000005.log"),
        log(&[batch(
            4,
            &[
                Op::Put(&navigation, &utf16("{\"view\":\"Été\"}")),
                Op::Put(&theme, &latin1("dark")),
                Op::Delete(&theme),
            ],
        )]),
    )
    .unwrap();

    let read = read_local_storage(dir.path()).unwrap();

    assert!(read.unreadable.is_empty());
    assert_eq!(read.values["pupitre.navigation.v1"], "{\"view\":\"Été\"}");
    assert_eq!(read.values["pupitre.sidebar.more"], large);
    assert!(!read.values.contains_key("pupitre.theme"));
    assert_eq!(read.values.len(), 2);
}

#[test]
fn names_a_table_it_cannot_parse_and_drops_a_torn_tail() {
    let dir = tempfile::tempdir().unwrap();
    let mut written = log(&[batch(
        1,
        &[Op::Put(
            &key("file://", "pupitre.onboarding"),
            &latin1("done"),
        )],
    )]);
    written.extend_from_slice(&[0, 0, 0, 0, 0xff, 0x00, 1, b'x']);

    fs::write(dir.path().join("000007.log"), written).unwrap();
    fs::write(dir.path().join("000006.ldb"), b"table").unwrap();

    let read = read_local_storage(dir.path()).unwrap();

    assert_eq!(read.unreadable, vec!["000006.ldb"]);
    assert_eq!(read.values["pupitre.onboarding"], "done");
}

fn internal(user_key: &[u8], sequence: u64, put: bool) -> Vec<u8> {
    [user_key, &((sequence << 8) | u64::from(put)).to_le_bytes()].concat()
}

fn block(entries: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();

    for (key, value) in entries {
        varint(0, &mut out);
        varint(key.len(), &mut out);
        varint(value.len(), &mut out);
        out.extend_from_slice(key);
        out.extend_from_slice(value);
    }

    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());

    out
}

fn literal_snappy(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    varint(data.len(), &mut out);

    for chunk in data.chunks(256) {
        out.push(61 << 2);
        out.extend_from_slice(&((chunk.len() - 1) as u16).to_le_bytes());
        out.extend_from_slice(chunk);
    }

    out
}

fn handle(offset: usize, size: usize) -> Vec<u8> {
    let mut out = Vec::new();
    varint(offset, &mut out);
    varint(size, &mut out);

    out
}

fn table(entries: &[(Vec<u8>, Vec<u8>)], compressed: bool) -> Vec<u8> {
    let raw = block(entries);
    let (stored, kind) = if compressed {
        (literal_snappy(&raw), 1)
    } else {
        (raw, 0)
    };

    let mut out = stored.clone();
    out.extend_from_slice(&[kind, 0, 0, 0, 0]);

    let last_key = entries.last().unwrap().0.clone();
    let index = block(&[(last_key, handle(0, stored.len()))]);
    let index_at = out.len();
    out.extend_from_slice(&index);
    out.extend_from_slice(&[0, 0, 0, 0, 0]);

    let mut footer = handle(0, 0);
    footer.extend(handle(index_at, index.len()));
    footer.resize(40, 0);
    footer.extend_from_slice(&0xdb47_7524_8b80_fb57u64.to_le_bytes());
    out.extend(footer);

    out
}

#[test]
fn reads_compacted_tables_and_lets_newer_writes_win() {
    let dir = tempfile::tempdir().unwrap();
    let onboarding = key("file://", "pupitre.onboarding");
    let theme = key("file://", "pupitre.theme");
    let language = key("file://", "pupitre.language");

    fs::write(
        dir.path().join("000004.ldb"),
        table(
            &[
                (internal(&language, 2, true), latin1("fr")),
                (internal(&onboarding, 1, true), latin1("started")),
                (internal(&theme, 3, true), latin1("light")),
            ],
            true,
        ),
    )
    .unwrap();
    fs::write(
        dir.path().join("000009.ldb"),
        table(&[(internal(&language, 5, false), Vec::new())], false),
    )
    .unwrap();
    fs::write(
        dir.path().join("000010.log"),
        log(&[batch(6, &[Op::Put(&onboarding, &latin1("done"))])]),
    )
    .unwrap();

    let read = read_local_storage(dir.path()).unwrap();

    assert!(read.unreadable.is_empty());
    assert_eq!(read.values["pupitre.onboarding"], "done");
    assert_eq!(read.values["pupitre.theme"], "light");
    assert!(!read.values.contains_key("pupitre.language"));
}

#[test]
fn prefers_the_packaged_origin_over_a_dev_server() {
    let dir = tempfile::tempdir().unwrap();

    fs::write(
        dir.path().join("000003.log"),
        log(&[batch(
            1,
            &[
                Op::Put(
                    &key("http://localhost:5173", "pupitre.theme"),
                    &latin1("dev"),
                ),
                Op::Put(&key("file://", "pupitre.theme"), &latin1("packaged")),
                Op::Put(
                    &key("http://localhost:5173", "pupitre.only.dev"),
                    &latin1("kept"),
                ),
            ],
        )]),
    )
    .unwrap();

    let read = read_local_storage(dir.path()).unwrap();

    assert_eq!(read.values["pupitre.theme"], "packaged");
    assert_eq!(read.values["pupitre.only.dev"], "kept");
}
