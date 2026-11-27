use std::fs;
use std::io::{self, Cursor};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use tempfile::TempDir;
use time::macros::datetime;

use super::*;
use crate::testing::{decoded, deep, fifo, go_vectors, link, names, put_file, set_modified, vector_tree};

fn vector_source(root: &Path) -> Source {
    Source {
        root: root.to_string_lossy().into_owned(),
        entries: vec![WHOLE.into()],
        skip: Some(excluding_dirs(vec!["node_modules".into()])),
        ..Source::default()
    }
}

fn tree() -> (TempDir, PathBuf) {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("tree");
    vector_tree(&root);

    (temp, root)
}

fn archived(source: &Source) -> Vec<u8> {
    let mut out = Vec::new();
    write(&mut out, source).unwrap();

    out
}

#[test]
fn a_tree_archives_byte_for_byte_as_go_writes_it() {
    let (_temp, root) = tree();
    let vectors = go_vectors();

    assert_eq!(archived(&vector_source(&root)), decoded(&vectors.tree));
    assert_eq!(fingerprint(&vector_source(&root), "project:full").unwrap(), vectors.fingerprint);
}

#[test]
fn small_files_archive_byte_for_byte_as_go_writes_them() {
    let files = [
        ArchivedFile {
            name: "etc/pupitre/install.json".into(),
            content: b"{}\n".to_vec(),
            mode: 0o600,
            modified: datetime!(2023-11-14 22:13:20.6 UTC),
        },
        ArchivedFile {
            name: "var/lib/pupitre/projects.running.json".into(),
            content: br#"["intranet"]"#.to_vec(),
            mode: 0o644,
            modified: datetime!(2023-11-14 22:13:21 UTC),
        },
    ];

    let mut out = Vec::new();
    write_files(&mut out, &files).unwrap();

    assert_eq!(out, decoded(&go_vectors().files));

    let read = read_files(Cursor::new(&out), 1 << 20).unwrap();
    assert_eq!(read["etc/pupitre/install.json"], b"{}\n");
    assert_eq!(read.len(), 2);
}

#[test]
fn what_go_archived_reads_back() {
    let read = read_files(Cursor::new(decoded(&go_vectors().tree)), 1 << 20).unwrap();

    assert_eq!(read["src/main.go"], b"package main\n");
    assert_eq!(read["src/caf\u{e9}.txt"], b"accents\n");
    assert_eq!(read[&format!("{}/file.txt", deep())], b"deep\n");
    assert_eq!(read[&format!("long-{}", "c".repeat(110))], b"long\n");
    assert_eq!(read["data.bin"].len(), 1500);
    assert!(!read.contains_key("node_modules/x/index.js"));

    match read_files(Cursor::new(decoded(&go_vectors().tree)), 100) {
        Err(ArchiveError::Oversized { name, size: 1500, limit: 100 }) => assert_eq!(name, "data.bin"),
        other => panic!("a file over the limit must be refused: {other:?}"),
    }
}

#[test]
fn a_project_leaves_out_what_a_build_restores() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    put_file(root, "src/main.go", b"package main", 0o640);
    put_file(root, ".git/HEAD", b"ref: refs/heads/feature", 0o640);
    put_file(root, ".env.local", b"SECRET=1", 0o640);
    put_file(root, "node_modules/left/index.js", b"left out", 0o640);
    put_file(root, "client/node_modules/deep/index.js", b"left out too", 0o640);
    put_file(root, "client/dist/app.js", b"built", 0o640);
    link("src/main.go", &root.join("inside"));
    link("/etc/passwd", &root.join("outside"));

    let source = Source {
        root: root.to_string_lossy().into_owned(),
        entries: vec![WHOLE.into()],
        skip: Some(excluding_dirs(vec!["node_modules".into(), "dist".into()])),
        ..Source::default()
    };

    let names = names(&archived(&source));

    for kept in ["src/main.go", ".git/HEAD", ".env.local", "inside", "client/"] {
        assert!(names.iter().any(|name| name == kept), "{kept} must be carried: {names:?}");
    }

    for left in ["node_modules", "client/node_modules", "client/dist", "outside"] {
        assert!(!names.iter().any(|name| name.starts_with(left)), "{left} must be left out: {names:?}");
    }
}

#[test]
fn the_fingerprint_moves_with_the_tree_and_only_with_it() {
    let (_temp, root) = tree();
    let source = vector_source(&root);

    let first = fingerprint(&source, "project:full").unwrap();
    assert_eq!(fingerprint(&source, "project:full").unwrap(), first);
    assert_ne!(fingerprint(&source, "project:env").unwrap(), first, "another flavor fingerprints differently");

    put_file(&root, "node_modules/x/index.js", b"changed but excluded", 0o644);
    assert_eq!(fingerprint(&source, "project:full").unwrap(), first, "an excluded folder must not move the fingerprint");

    set_modified(&root.join("src/main.go"), 1_800_000_000_000_000_000);
    assert_ne!(fingerprint(&source, "project:full").unwrap(), first, "a touched file must move the fingerprint");
}

#[test]
fn a_project_whose_folder_is_a_link_is_carried_from_where_it_leads() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    put_file(home, "work/intranet/src/main.go", b"package main", 0o644);
    put_file(home, "work/intranet/.env", b"SECRET=1", 0o644);
    link("../work/intranet", &home.join("projects/intranet"));

    let source = Source {
        root: home.join("projects/intranet").to_string_lossy().into_owned(),
        entries: vec![WHOLE.into()],
        area: home.to_string_lossy().into_owned(),
        ..Source::default()
    };

    let names = names(&archived(&source));
    assert!(
        names.contains(&"src/main.go".into()) && names.contains(&".env".into()),
        "the folder the link leads to must be carried: {names:?}"
    );

    fingerprint(&source, "project:full").unwrap();
}

#[test]
fn an_extra_path_that_is_a_link_is_carried_under_its_own_name() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    put_file(home, "archive/notes/todo.md", b"- restore everything", 0o644);
    link("archive/notes", &home.join("notes"));

    let home_text = home.to_string_lossy().into_owned();
    let source = Source { root: home_text.clone(), entries: vec!["notes".into()], area: home_text, ..Source::default() };

    let out = archived(&source);
    assert_eq!(names(&out), ["notes/", "notes/todo.md"]);
    assert_eq!(read_files(Cursor::new(&out), 1 << 10).unwrap()["notes/todo.md"], b"- restore everything");
}

#[test]
fn a_link_that_leads_out_of_the_area_is_refused_not_emptied() {
    let temp = TempDir::new().unwrap();
    let elsewhere = TempDir::new().unwrap();
    let home = temp.path();
    put_file(elsewhere.path(), "secret", b"root only", 0o600);
    link(&elsewhere.path().to_string_lossy(), &home.join("projects/intranet"));
    link(&elsewhere.path().to_string_lossy(), &home.join("notes"));

    let home_text = home.to_string_lossy().into_owned();
    let sources = [
        Source {
            root: home.join("projects/intranet").to_string_lossy().into_owned(),
            entries: vec![WHOLE.into()],
            area: home_text.clone(),
            ..Source::default()
        },
        Source { root: home_text.clone(), entries: vec!["notes".into()], area: home_text, ..Source::default() },
    ];

    for source in sources {
        assert!(matches!(write(&mut io::sink(), &source), Err(ArchiveError::Outside { .. })), "{:?}", source.entries);
        assert!(matches!(fingerprint(&source, "project:full"), Err(ArchiveError::Outside { .. })), "{:?}", source.entries);
    }
}

#[test]
fn resolve_says_where_a_link_ends() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    put_file(home, "work/intranet/README", b"hello", 0o644);
    link("../work/intranet", &home.join("projects/intranet"));
    link("../work/gone", &home.join("projects/gone"));

    let home_text = home.to_string_lossy();
    let resolved = resolve(&home.join("projects/intranet").to_string_lossy(), &home_text).unwrap();

    assert_eq!(resolved, fs::canonicalize(home.join("work/intranet")).unwrap().to_string_lossy());
    assert!(resolve(&home.join("projects/gone").to_string_lossy(), &home_text).is_err(), "a link that leads nowhere cannot be followed");
}

#[test]
fn without_an_area_a_link_is_never_followed() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    put_file(home, "archive/notes/todo.md", b"- restore everything", 0o644);
    link("archive/notes", &home.join("notes"));

    let source = Source { root: home.to_string_lossy().into_owned(), entries: vec!["notes".into()], ..Source::default() };

    assert_eq!(names(&archived(&source)), ["notes"], "the link alone must be kept");
}

#[test]
fn a_missing_root_or_entry_archives_nothing() {
    let temp = TempDir::new().unwrap();
    let source = Source { root: temp.path().join("gone").to_string_lossy().into_owned(), entries: vec![WHOLE.into()], ..Source::default() };

    assert_eq!(archived(&source), vec![0; 1024]);
}

fn swapped(replace: impl FnOnce(&Path)) -> (TempDir, PathBuf, Metadata) {
    let temp = TempDir::new().unwrap();
    let full = temp.path().join("notes.txt");
    fs::write(&full, "seen by the walk").unwrap();

    let walked = fs::symlink_metadata(&full).unwrap();
    replace(&full);

    (temp, full, walked)
}

fn archived_file(full: &Path, walked: &Metadata) -> Vec<u8> {
    let mut out = Vec::new();
    write_file(&mut out, b"notes.txt", full, walked).unwrap();

    out
}

#[test]
fn a_file_swapped_for_a_pipe_is_left_out_without_waiting_on_it() {
    let (_temp, full, walked) = swapped(|full| {
        fs::remove_file(full).unwrap();
        fifo(full);
    });

    assert!(archived_file(&full, &walked).is_empty(), "a pipe went into the archive");
}

#[test]
fn a_file_swapped_for_a_link_is_never_followed() {
    let secrets = TempDir::new().unwrap();
    let secret = secrets.path().join("shadow");
    fs::write(&secret, "root's own").unwrap();

    let (_temp, full, walked) = swapped(|full| {
        fs::remove_file(full).unwrap();
        symlink(&secret, full).unwrap();
    });

    assert!(archived_file(&full, &walked).is_empty(), "the archive followed a link planted after the walk");
}

#[test]
fn a_file_swapped_for_another_is_left_out() {
    let (_temp, full, walked) = swapped(|full| {
        let planted = full.with_extension("planted");
        fs::write(&planted, "planted after the walk").unwrap();
        fs::rename(&planted, full).unwrap();
    });

    assert!(archived_file(&full, &walked).is_empty(), "another file than the walk saw went in");
}

#[test]
fn a_climbing_or_absolute_name_is_refused() {
    for name in ["../x", "a/../../x", "/etc/owned", ""] {
        assert_eq!(clean_name(name), None, "{name:?}");
    }

    assert_eq!(clean_name("a/./b/"), Some("a/b".into()));
    assert_eq!(clean_name("a/../b"), Some("b".into()));

    let mut hostile = Vec::new();
    tar::write_header(&mut hostile, &tar::Header { name: b"../x", typeflag: tar::TYPE_REG, mode: 0o644, size: 0, mtime: 0, linkname: b"" })
        .unwrap();
    tar::finish(&mut hostile).unwrap();

    assert!(matches!(read_files(Cursor::new(hostile), 10), Err(ArchiveError::Unsafe { name }) if name == "../x"));
}

#[test]
fn inside_reads_a_link_against_its_own_folder() {
    assert!(inside("/home/dev", "notes/link", "../src/main.go"));
    assert!(inside("/home/dev", "link", "."));
    assert!(!inside("/home/dev", "link", ".."));
    assert!(!inside("/home/dev", "a/link", "../../etc"));
    assert!(!inside("/home/dev", "link", "/etc/passwd"));
    assert!(inside("/home/dev", "link", "/home/dev/src"));
    assert!(!inside("/home/dev", "link", "/home/developer"));
}
