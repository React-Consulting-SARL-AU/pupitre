use std::fs::{self, File, FileTimes};
use std::io::Cursor;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct GoVectors {
    pub(crate) tree: String,
    pub(crate) fingerprint: String,
    pub(crate) files: String,
    pub(crate) headers: Vec<String>,
    pub(crate) part: String,
    pub(crate) private_key: String,
}

/// Written by Go's archive and seal packages, from the tree `vector_tree` builds, by vectors/go_vectors_test.go.
pub(crate) fn go_vectors() -> GoVectors {
    serde_json::from_str(include_str!("../vectors/go.json")).unwrap()
}

pub(crate) fn decoded(value: &str) -> Vec<u8> {
    STANDARD.decode(value).unwrap()
}

pub(crate) fn set_modified(path: &Path, nanos: u64) {
    let moment = UNIX_EPOCH + Duration::from_nanos(nanos);

    File::open(path).unwrap().set_times(FileTimes::new().set_accessed(moment).set_modified(moment)).unwrap();
}

pub(crate) fn put_file(root: &Path, rel: &str, content: &[u8], mode: u32) {
    let full = root.join(rel);

    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(&full, content).unwrap();
    fs::set_permissions(&full, fs::Permissions::from_mode(mode)).unwrap();
}

pub(crate) fn link(target: &str, at: &Path) {
    fs::create_dir_all(at.parent().unwrap()).unwrap();
    symlink(target, at).unwrap();
}

pub(crate) fn fifo(at: &Path) {
    let path = std::ffi::CString::new(at.as_os_str().as_encoded_bytes()).unwrap();

    // SAFETY: mkfifo only reads the NUL-terminated path it is handed.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o644) }, 0);
}

pub(crate) fn deep() -> String {
    format!("deep/{}/{}", "a".repeat(60), "b".repeat(60))
}

/// The tree Go's vectors were written from, rebuilt to the nanosecond.
pub(crate) fn vector_tree(root: &Path) {
    let data: Vec<u8> = (0..1500).map(|at| (at % 251) as u8).collect();
    let long = format!("long-{}", "c".repeat(110));
    let deep_file = format!("{}/file.txt", deep());

    let files: [(&str, &[u8], u32, u64); 7] = [
        ("src/main.go", b"package main\n", 0o640, 1_700_000_000_400_000_000),
        ("src/caf\u{e9}.txt", b"accents\n", 0o644, 1_700_000_000_500_000_000),
        (&deep_file, b"deep\n", 0o600, 1_700_000_002_000_000_000),
        (&long, b"long\n", 0o644, 1_700_000_003_000_000_000),
        ("bin/tool", b"#!/bin/sh\n", 0o4755, 1_700_000_004_000_000_000),
        ("node_modules/x/index.js", b"skipped", 0o644, 1_700_000_005_000_000_000),
        ("data.bin", &data, 0o644, 1_700_000_006_000_000_000),
    ];

    fs::create_dir_all(root).unwrap();
    for (rel, content, mode, _) in &files {
        put_file(root, rel, content, *mode);
    }

    link("/etc/passwd", &root.join("outside"));
    fifo(&root.join("pipe"));

    for (rel, _, _, nanos) in &files {
        set_modified(&root.join(rel), *nanos);
    }

    fs::set_permissions(root.join("deep").join("a".repeat(60)), fs::Permissions::from_mode(0o700)).unwrap();
    for dir in [
        deep(),
        format!("deep/{}", "a".repeat(60)),
        "deep".into(),
        "bin".into(),
        "node_modules/x".into(),
        "node_modules".into(),
        "src".into(),
        ".".into(),
    ] {
        set_modified(&root.join(dir), 1_700_000_020_250_000_000);
    }
}

pub(crate) fn names(archived: &[u8]) -> Vec<String> {
    let mut archive = ::tar::Archive::new(Cursor::new(archived));

    archive.entries().unwrap().map(|entry| String::from_utf8_lossy(&entry.unwrap().path_bytes()).into_owned()).collect()
}
