use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::time::{Duration, UNIX_EPOCH};

use sys::{DEFAULT_MODE, KEEP_MODE, NODE_DIR, NODE_FILE, NODE_LINK, Real, Sys};

use super::support::{TempDir, me, perm};

fn write(path: &str, content: &str, mode: u32) {
    std::fs::write(path, content).unwrap();
    std::fs::set_permissions(path, PermissionsExt::from_mode(mode)).unwrap();
}

fn entries(dir: &str) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

#[test]
fn real_write_file_is_atomic_and_keeps_mode() {
    let dir = TempDir::new();
    let path = dir.join("env");

    Real.write_file(&path, b"A=1\n", 0o600).unwrap();

    assert_eq!(perm(&path), 0o600);
    assert_eq!(entries(dir.path()), 1, "temporary file left behind");
    assert!(Real.exists(&path).unwrap());

    Real.remove(&path).unwrap();
    assert!(Real.remove(&path).is_ok(), "removing an absent file must be a no-op");
    assert!(!Real.exists(&path).unwrap(), "file still exists after Remove");
}

#[test]
fn real_write_file_fails_without_directory() {
    let dir = TempDir::new();

    let error = Real.write_file(&dir.join("missing/env"), b"x", 0o600).unwrap_err();
    assert_eq!(error.to_string(), format!("open {}: no such file or directory", dir.join("missing")));
}

#[test]
fn real_read_dir_names_folders_and_leaves_symlinks_alone() {
    let dir = TempDir::new();
    std::fs::create_dir(dir.join("api")).unwrap();
    std::fs::write(dir.join("README.md"), "hello").unwrap();
    std::os::unix::fs::symlink(dir.path(), dir.join("loop")).unwrap();

    let found: Vec<(String, bool)> = Real.read_dir(dir.path()).unwrap().into_iter().map(|entry| (entry.name, entry.dir)).collect();
    assert_eq!(found, [("README.md".to_string(), false), ("api".to_string(), true), ("loop".to_string(), false)]);

    let absent = Real.read_dir(&dir.join("absent")).unwrap_err();
    assert_eq!(absent.to_string(), format!("open {}: no such file or directory", dir.join("absent")));
}

#[test]
fn real_owner_reads_the_link_not_its_target() {
    let dir = TempDir::new();
    let (target, link) = (dir.join("target"), dir.join("link"));
    std::fs::write(&target, "x").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();

    let me = me();
    for path in [dir.path(), &target, &link] {
        assert_eq!(Real.owner(path).unwrap(), me, "Owner({path})");
    }

    assert!(Real.owner(&dir.join("absent")).unwrap_err().is_not_exist());
    Real.chown(&link, &me, "").unwrap();
}

#[test]
fn real_write_file_applies_the_mode_and_keeps_the_owner_of_an_existing_file() {
    let dir = TempDir::new();
    let path = dir.join("authorized_keys");
    write(&path, "old\n", 0o644);
    let before = std::fs::metadata(&path).unwrap();

    Real.write_file(&path, b"new\n", 0o600).unwrap();

    let after = std::fs::metadata(&path).unwrap();
    assert_eq!(after.mode() & 0o777, 0o600, "the requested mode applies");
    assert_eq!((after.uid(), after.gid()), (before.uid(), before.gid()));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new\n");
}

#[test]
fn real_read_file_in_refuses_a_link_that_leaves_the_root() {
    let (outside, root) = (TempDir::new(), TempDir::new());
    let secret = outside.join("shadow");
    write(&secret, "root:x\n", 0o600);
    write(&root.join("authorized_keys"), "ssh-ed25519 AAAA\n", 0o600);
    std::os::unix::fs::symlink(&secret, root.join("planted")).unwrap();
    std::os::unix::fs::symlink("authorized_keys", root.join("inside")).unwrap();

    assert_eq!(Real.read_file_in(root.path(), "authorized_keys").unwrap(), b"ssh-ed25519 AAAA\n");
    assert_eq!(Real.read_file_in(root.path(), "inside").unwrap(), b"ssh-ed25519 AAAA\n", "a link that stays inside is followed");

    for rel in ["planted".to_string(), format!("../{}/shadow", outside.base()), secret.clone()] {
        let refused = Real.read_file_in(root.path(), &rel);
        assert!(refused.is_err(), "{rel} read {refused:?} through the root");
    }

    assert_eq!(Real.read_file_in(root.path(), "planted").unwrap_err().to_string(), "openat planted: path escapes from parent");
    assert!(Real.read_file_in(root.path(), "absent").unwrap_err().is_not_exist());
}

#[test]
fn real_append_file_creates_then_adds() {
    let dir = TempDir::new();
    let path = dir.join("web.log");
    let me = me();

    Real.append_file(&path, b"first\n", &me).unwrap();
    Real.append_file(&path, b"second\n", &me).unwrap();

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "first\nsecond\n");
    assert_eq!(perm(&path), 0o644);
    assert!(Real.append_file(&TempDir::new().join("missing/web.log"), b"x", "").is_err(), "a missing folder must fail");
}

#[test]
fn real_stat_describes_a_regular_file_and_refuses_the_rest() {
    let dir = TempDir::new();
    let path = dir.join("login.png");
    std::fs::write(&path, vec![0u8; 24_000]).unwrap();

    let when = UNIX_EPOCH + Duration::from_secs(1_788_519_600);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(when).unwrap();

    let (size, mtime) = Real.stat(&path).unwrap();
    assert_eq!((size, mtime.unix_timestamp()), (24_000, 1_788_519_600));

    std::os::unix::fs::symlink(&path, dir.join("link.png")).unwrap();

    for refused in [dir.path().to_string(), dir.join("link.png"), dir.join("absent")] {
        assert!(Real.stat(&refused).is_err(), "{refused} must not be described as a file");
    }

    assert_eq!(Real.stat(dir.path()).unwrap_err().to_string(), format!("stat {}: invalid argument", dir.path()));
}

#[test]
fn real_list_in_and_stat_in_describe_what_is_on_the_disk() {
    let (outside, root) = (TempDir::new(), TempDir::new());
    write(&outside.join("shadow"), "root:x\n", 0o600);
    std::fs::create_dir_all(root.join("notes")).unwrap();
    write(&root.join("notes/readme.md"), "# flyleaf\n", 0o644);
    std::os::unix::fs::symlink("readme.md", root.join("notes/inside")).unwrap();
    std::os::unix::fs::symlink(outside.join("shadow"), root.join("notes/planted")).unwrap();

    let nodes = Real.list_in(root.path(), "notes").unwrap();
    let kinds: Vec<(&str, &str)> = nodes.iter().map(|node| (node.name.as_str(), node.kind)).collect();
    assert_eq!(kinds, [("inside", NODE_LINK), ("planted", NODE_LINK), ("readme.md", NODE_FILE)]);

    let file = Real.stat_in(root.path(), "notes/readme.md").unwrap();
    assert!(file.kind == NODE_FILE && file.size_bytes == 10 && file.mode == 0o644, "StatIn = {file:?}");

    let folder = Real.stat_in(root.path(), "").unwrap();
    assert_eq!(folder.kind, NODE_DIR, "the root describes itself");

    let link = Real.stat_in(root.path(), "notes/inside").unwrap();
    assert!(link.kind == NODE_LINK && link.size_bytes == 10 && link.name == "inside", "a link inside is described by its target: {link:?}");

    let planted = Real.stat_in(root.path(), "notes/planted").unwrap_err();
    assert_eq!(planted.to_string(), "statat notes/planted: path escapes from parent");

    let listed = Real.list_in(root.path(), &format!("../{}", outside.base())).unwrap_err();
    assert_eq!(listed.to_string(), format!("readdir ../{}: invalid argument", outside.base()));
}

#[test]
fn real_write_file_in_replaces_atomically_and_keeps_the_mode() {
    let root = TempDir::new();
    std::fs::create_dir_all(root.join("notes")).unwrap();
    write(&root.join("notes/readme.md"), "# flyleaf\n", 0o640);

    Real.write_file_in(root.path(), "notes/readme.md", "", "réécrit\n".as_bytes()).unwrap();

    assert_eq!(std::fs::read_to_string(root.join("notes/readme.md")).unwrap(), "réécrit\n");
    assert_eq!(perm(&root.join("notes/readme.md")), 0o640, "the mode of the replaced file changed");

    Real.write_file_in(root.path(), "notes/todo.md", "", b"- rien\n").unwrap();
    assert_eq!(entries(&root.join("notes")), 2, "the write left something behind");
    assert_eq!(perm(&root.join("notes/todo.md")), DEFAULT_MODE);

    assert!(Real.write_file_in(root.path(), "../escape.md", "", b"").is_err(), "a write left the root");
}

#[test]
fn real_mkdir_rename_and_remove_stay_inside_the_root() {
    let root = TempDir::new();

    Real.mkdir_in(root.path(), "notes/drafts", "").unwrap();
    assert!(Real.mkdir_in(root.path(), "notes/drafts", "").is_ok(), "a folder already there is not an error");
    assert_eq!(perm(&root.join("notes/drafts")), 0o755);

    Real.write_file_in(root.path(), "notes/drafts/one.md", "", b"un\n").unwrap();
    Real.rename_in(root.path(), "notes/drafts/one.md", "notes/one.md").unwrap();
    assert!(std::fs::symlink_metadata(root.join("notes/one.md")).is_ok(), "the entry did not travel");

    let refused = Real.remove_in(root.path(), "notes", false).unwrap_err();
    assert_eq!(refused.to_string(), "removeat notes: directory not empty");

    Real.remove_in(root.path(), "notes", true).unwrap();
    assert!(std::fs::symlink_metadata(root.join("notes")).is_err(), "the folder is still there");

    let escaped = Real.remove_in(root.path(), "../escape", true).unwrap_err();
    assert_eq!(escaped.to_string(), "RemoveAll ../escape: path escapes from parent");
    assert!(Real.mkdir_in(root.path(), "/abs", "").is_err(), "an absolute folder is refused");
}

#[test]
fn real_remove_all_in_counts_what_went_and_never_what_a_link_leads_to() {
    let (root, outside) = (TempDir::new(), TempDir::new());
    std::fs::create_dir_all(root.join("deps/a/b")).unwrap();
    std::fs::write(root.join("deps/one"), "1").unwrap();
    std::fs::write(root.join("deps/a/b/two"), "2").unwrap();
    std::fs::write(outside.join("kept"), "3").unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join("deps/link")).unwrap();

    assert_eq!(Real.remove_all_in(root.path(), "deps").unwrap(), 6);
    assert!(std::fs::symlink_metadata(root.join("deps")).is_err(), "the folder is still there");
    assert!(std::fs::metadata(outside.join("kept")).is_ok(), "a link was followed");
    assert_eq!(Real.remove_all_in(root.path(), "deps").unwrap(), 0);
}

#[test]
fn real_list_first_in_describes_only_the_first_names() {
    let root = TempDir::new();
    for name in ["c", "a", "b"] {
        std::fs::write(root.join(name), name).unwrap();
    }

    let (nodes, more) = Real.list_first_in(root.path(), "", 2).unwrap();

    assert_eq!(nodes.iter().map(|node| node.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert!(more);
    assert!(!Real.list_first_in(root.path(), "", 3).unwrap().1);
}

#[test]
fn real_write_file_keeps_the_mode_when_asked_to() {
    let dir = TempDir::new();
    let kept = dir.join("kept");
    write(&kept, "old\n", 0o640);

    Real.write_file(&kept, b"new\n", KEEP_MODE).unwrap();
    assert_eq!(perm(&kept), 0o640, "want the existing 640");

    let fresh = dir.join("fresh");
    Real.write_file(&fresh, b"new\n", KEEP_MODE).unwrap();
    assert_eq!(perm(&fresh), DEFAULT_MODE);
}

#[test]
fn real_write_file_in_writes_through_a_link_that_stays_inside() {
    let root = TempDir::new();
    std::fs::create_dir_all(root.join("etc")).unwrap();
    write(&root.join("etc/config.toml"), "a = 1\n", 0o640);
    std::os::unix::fs::symlink("etc/config.toml", root.join("config.toml")).unwrap();
    std::os::unix::fs::symlink("config.toml", root.join("alias.toml")).unwrap();

    Real.write_file_in(root.path(), "alias.toml", "", b"a = 2\n").unwrap();

    assert_eq!(std::fs::read_to_string(root.join("etc/config.toml")).unwrap(), "a = 2\n");
    assert_eq!(perm(&root.join("etc/config.toml")), 0o640, "the target's mode changed");

    for link in ["config.toml", "alias.toml"] {
        assert!(std::fs::symlink_metadata(root.join(link)).unwrap().file_type().is_symlink(), "{link} is no longer a link");
    }
}

#[test]
fn real_write_file_in_refuses_a_link_that_leaves_the_root() {
    let (outside, root) = (TempDir::new(), TempDir::new());
    let secret = outside.join("shadow");
    write(&secret, "root:x\n", 0o600);
    std::os::unix::fs::symlink(&secret, root.join("absolute")).unwrap();
    std::os::unix::fs::symlink(format!("../{}/shadow", outside.base()), root.join("relative")).unwrap();
    std::os::unix::fs::symlink("loop", root.join("loop")).unwrap();

    let refusals: Vec<String> = ["absolute", "relative", "loop"]
        .iter()
        .map(|rel| Real.write_file_in(root.path(), rel, "", b"owned\n").unwrap_err().to_string())
        .collect();

    assert_eq!(
        refusals,
        [
            "openat absolute: invalid cross-device link".to_string(),
            format!("openat ../{}/shadow: invalid cross-device link", outside.base()),
            "openat loop: too many levels of symbolic links".to_string(),
        ]
    );
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "root:x\n", "the file outside the root was written");
}

#[test]
fn real_reads_a_journal_by_ranges() {
    let dir = TempDir::new();
    let path = dir.join("web.log");
    std::fs::write(&path, "one\ntwo\nthree\n").unwrap();

    let ranged = Real.ranged().unwrap();

    assert_eq!(ranged.read_tail(&path, 6).unwrap(), b"three\n");
    assert_eq!(ranged.read_tail(&path, 1024).unwrap(), b"one\ntwo\nthree\n");
    assert_eq!(ranged.read_from(&path, 4).unwrap(), b"two\nthree\n");

    std::fs::write(&path, "new\n").unwrap();
    assert_eq!(ranged.read_from(&path, 14).unwrap(), b"new\n", "a file shorter than the offset is read from its start");

    assert!(ranged.read_tail(&dir.join("absent"), 10).unwrap_err().is_not_exist());
}

#[test]
fn real_read_file_names_what_failed_as_go() {
    let dir = TempDir::new();

    assert_eq!(
        Real.read_file(&dir.join("absent")).unwrap_err().to_string(),
        format!("open {}: no such file or directory", dir.join("absent"))
    );
    assert_eq!(Real.read_file(dir.path()).unwrap_err().to_string(), format!("read {}: is a directory", dir.path()));
}
