use std::fs;
use std::io::{Cursor, Read};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;

use tempfile::TempDir;

use super::*;
use crate::archive::tar::{self, Header, TYPE_DIR, TYPE_REG, TYPE_SYMLINK};
use crate::archive::{Source, WHOLE, excluding_dirs, write};
use crate::testing::{link, put_file};

fn hostile(entries: &[(Header<'_>, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();

    for (header, content) in entries {
        tar::write_header(&mut out, header).unwrap();
        out.extend_from_slice(content);
        tar::pad(&mut out, content.len() as i64).unwrap();
    }

    tar::finish(&mut out).unwrap();

    out
}

fn regular<'a>(name: &'a str, content: &[u8]) -> Header<'a> {
    Header { name: name.as_bytes(), typeflag: TYPE_REG, mode: 0o644, size: content.len() as i64, mtime: 0, linkname: b"" }
}

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn root(dir: &Path) -> Root {
    Root::open(&dir.to_string_lossy()).unwrap()
}

#[test]
fn a_project_comes_back_as_it_was_without_what_a_build_restores() {
    let source_dir = TempDir::new().unwrap();
    let from = source_dir.path();
    put_file(from, "src/main.go", b"package main", 0o640);
    put_file(from, ".git/HEAD", b"ref: refs/heads/feature", 0o640);
    put_file(from, ".env.local", b"SECRET=1", 0o640);
    put_file(from, "node_modules/left/index.js", b"left out", 0o640);
    put_file(from, "client/dist/app.js", b"built", 0o640);
    link("src/main.go", &from.join("inside"));
    link("/etc/passwd", &from.join("outside"));

    let source = Source {
        root: from.to_string_lossy().into_owned(),
        entries: vec![WHOLE.into()],
        skip: Some(excluding_dirs(vec!["node_modules".into(), "dist".into()])),
        ..Source::default()
    };

    let mut archived = Vec::new();
    write(&mut archived, &source).unwrap();

    let target = TempDir::new().unwrap();
    extract(Cursor::new(archived), &target.path().to_string_lossy(), UNCHANGED).unwrap();

    for rel in ["src/main.go", ".git/HEAD", ".env.local"] {
        assert!(target.path().join(rel).exists(), "{rel} must come back");
    }

    for rel in ["node_modules", "client/dist", "outside"] {
        assert!(fs::symlink_metadata(target.path().join(rel)).is_err(), "{rel} must be left out");
    }

    assert_eq!(fs::read_link(target.path().join("inside")).unwrap().to_string_lossy(), "src/main.go");
    assert_eq!(fs::metadata(target.path().join("src/main.go")).unwrap().permissions().mode() & 0o777, 0o640);
}

#[test]
fn an_entry_that_climbs_out_is_refused() {
    let cases = [
        regular("../escape", b""),
        regular("/etc/owned", b""),
        Header { name: b"link", typeflag: TYPE_SYMLINK, mode: 0o777, size: 0, mtime: 0, linkname: b"../../etc" },
        Header { name: b"abs", typeflag: TYPE_SYMLINK, mode: 0o777, size: 0, mtime: 0, linkname: b"/etc" },
    ];

    for header in cases {
        let target = TempDir::new().unwrap();
        let name = String::from_utf8_lossy(header.name).into_owned();

        let outcome = extract(Cursor::new(hostile(&[(header, b"")])), &target.path().to_string_lossy(), UNCHANGED);
        assert!(matches!(outcome, Err(ArchiveError::Unsafe { .. })), "{name}: {outcome:?}");
    }
}

/// sub/up names the root and escape names sub/up/../..: each looks inside alone, yet escape leads above the root on disk.
#[test]
fn a_chain_of_links_that_leads_out_is_removed_and_refused() {
    let archived = hostile(&[
        (Header { name: b"sub/", typeflag: TYPE_DIR, mode: 0o755, size: 0, mtime: 0, linkname: b"" }, b""),
        (Header { name: b"sub/up", typeflag: TYPE_SYMLINK, mode: 0o777, size: 0, mtime: 0, linkname: b".." }, b""),
        (Header { name: b"escape", typeflag: TYPE_SYMLINK, mode: 0o777, size: 0, mtime: 0, linkname: b"sub/up/../.." }, b""),
    ]);

    let target = TempDir::new().unwrap();
    let outcome = extract(Cursor::new(archived), &target.path().to_string_lossy(), UNCHANGED);

    assert!(matches!(&outcome, Err(ArchiveError::Unsafe { name }) if name == "escape"), "{outcome:?}");
    assert!(fs::symlink_metadata(target.path().join("escape")).is_err(), "a link leading out must not stay on the disk");
    assert!(fs::symlink_metadata(target.path().join("sub/up")).is_ok(), "a link that ends inside stays");
}

#[test]
fn a_link_planted_in_the_tree_is_never_written_through() {
    let target = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    symlink(outside.path(), target.path().join("trap")).unwrap();

    extract(Cursor::new(hostile(&[(regular("trap/payload", b"x"), b"x")])), &target.path().to_string_lossy(), UNCHANGED).unwrap();

    assert!(!outside.path().join("payload").exists(), "nothing may land outside the root");
    assert!(fs::symlink_metadata(target.path().join("trap")).unwrap().is_dir(), "the link must give way to a folder of the root");
}

#[test]
fn swap_replaces_a_folder_whole() {
    let parent = TempDir::new().unwrap();
    put_file(&parent.path().join("intranet"), "stale.txt", b"gone after the swap", 0o644);
    let scoped = root(parent.path());

    let staged = staging(&scoped, ".", "intranet", UNCHANGED).unwrap();
    put_file(&parent.path().join(&staged), "fresh.txt", b"restored", 0o644);

    swap(&scoped, &staged, "intranet").unwrap();

    assert!(!parent.path().join("intranet/stale.txt").exists(), "the folder must be replaced whole");
    assert_eq!(text(&parent.path().join("intranet/fresh.txt")), "restored");
    assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 1, "nothing but the project may be left beside it");
}

/// A running binary refuses writes (ETXTBSY): the restored file takes its place, and the holder keeps the old one.
#[test]
fn a_file_in_use_is_replaced_not_written_into() {
    let target = TempDir::new().unwrap();
    put_file(target.path(), "bin/tool", b"old binary", 0o755);
    let mut held = fs::File::open(target.path().join("bin/tool")).unwrap();

    let header = Header { mtime: 1_700_000_000, mode: 0o755, ..regular("bin/tool", b"new binary") };
    extract(Cursor::new(hostile(&[(header, b"new binary")])), &target.path().to_string_lossy(), UNCHANGED).unwrap();

    let mut kept = String::new();
    held.read_to_string(&mut kept).unwrap();
    assert_eq!(kept, "old binary");

    let restored = target.path().join("bin/tool");
    assert_eq!(text(&restored), "new binary");

    let info = fs::metadata(&restored).unwrap();
    assert_eq!((info.permissions().mode() & 0o777, info.mtime()), (0o755, 1_700_000_000));
    assert_eq!(fs::read_dir(target.path().join("bin")).unwrap().count(), 1, "nothing staged may stay behind");
}

/// Root restores in dev's home: a folder on the way that dev turned into an outward link must be refused.
#[test]
fn swap_stays_under_its_root_when_a_folder_on_the_way_is_a_link() {
    let home = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    put_file(outside.path(), "profile.d/keep.sh", b"root's own", 0o644);
    symlink(outside.path(), home.path().join("etc")).unwrap();

    let scoped = root(home.path());
    let staged = staging(&scoped, ".", "path", UNCHANGED).unwrap();
    put_file(&home.path().join(&staged), "profile.d/evil.sh", b"planted", 0o644);

    assert!(swap(&scoped, &format!("{staged}/profile.d"), "etc/profile.d").is_err(), "a swap must not go through a link out of its root");
    assert!(!outside.path().join("profile.d/evil.sh").exists(), "nothing may land where the link leads");
    assert_eq!(text(&outside.path().join("profile.d/keep.sh")), "root's own");
    assert!(staging(&scoped, "etc", "project", UNCHANGED).is_err(), "a staging folder must not be made through a link out of its root");
}

/// The staging folder is dev's: swapped for an outward link after creation, it must not carry the extraction out.
#[test]
fn extract_in_refuses_a_staging_folder_swapped_for_a_link() {
    let home = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    let scoped = root(home.path());

    let staged = staging(&scoped, ".", "path", UNCHANGED).unwrap();
    fs::remove_dir(home.path().join(&staged)).unwrap();
    symlink(outside.path(), home.path().join(&staged)).unwrap();

    let archived = hostile(&[(regular("cron.d/evil", b"planted"), b"planted")]);
    assert!(extract_in(Cursor::new(archived), &scoped, &staged, UNCHANGED).is_err());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0, "nothing may land where the link leads");
}

#[test]
fn folders_get_their_mode_and_date_last_and_make_dirs_refuses_a_climb() {
    let target = TempDir::new().unwrap();
    let archived = hostile(&[
        (Header { name: b"locked/", typeflag: TYPE_DIR, mode: 0o555, size: 0, mtime: 1_600_000_000, linkname: b"" }, b""),
        (regular("locked/inside.txt", b"in"), b"in"),
    ]);

    extract(Cursor::new(archived), &target.path().to_string_lossy(), UNCHANGED).unwrap();

    let info = fs::metadata(target.path().join("locked")).unwrap();
    assert_eq!((info.permissions().mode() & 0o777, info.mtime()), (0o555, 1_600_000_000));
    fs::set_permissions(target.path().join("locked"), fs::Permissions::from_mode(0o755)).unwrap();

    let scoped = root(target.path());
    assert!(matches!(make_dirs(&scoped, "../out", UNCHANGED), Err(ArchiveError::Unsafe { .. })));
    make_dirs(&scoped, "a/b/c", UNCHANGED).unwrap();
    assert!(target.path().join("a/b/c").is_dir());
}

#[test]
fn the_current_account_is_found_by_name() {
    let name = std::env::var("USER").unwrap_or_else(|_| "root".into());
    let owner = lookup(&name).unwrap();

    // SAFETY: getuid has no preconditions.
    assert_eq!(owner.uid as u32, unsafe { libc::getuid() });
    assert!(lookup("no-such-account-here").is_err());
}
