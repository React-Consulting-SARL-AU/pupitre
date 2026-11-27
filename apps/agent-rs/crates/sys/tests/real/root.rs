use sys::root::Root;
use time::macros::datetime;

use super::support::{TempDir, perm, plant, seed, unchanged};

#[test]
fn a_root_links_changes_modes_and_dates_with_go_s_refusals() {
    let (dir, outside) = (TempDir::new(), TempDir::new());
    seed(&outside.join("shadow"), "root:secret");
    plant(&outside.join("shadow"), &dir.join("planted"));
    seed(&dir.join("file"), "x");
    plant("file", &dir.join("inner"));

    let scoped = Root::open(dir.path()).unwrap();
    let at = datetime!(2026-09-19 03:15 UTC);

    let refusals = [
        scoped.symlink("x", "../escape"),
        scoped.symlink("x", "file"),
        scoped.symlink("x", "absent/link"),
        scoped.chmod("planted", 0o644),
        scoped.chmod("absent", 0o644),
        scoped.chtimes("planted", Some(at), Some(at)),
        scoped.chtimes("absent", Some(at), Some(at)),
        scoped.lchown("absent", -1, -1),
        scoped.chmod("", 0o644),
        scoped.chmod("file/", 0o644),
    ]
    .map(|refused| refused.unwrap_err().to_string());

    assert_eq!(
        refusals,
        [
            "symlinkat x ../escape: path escapes from parent",
            "symlinkat x file: file exists",
            "symlinkat x absent/link: no such file or directory",
            "chmodat planted: path escapes from parent",
            "chmodat absent: no such file or directory",
            "chtimesat planted: path escapes from parent",
            "chtimesat absent: no such file or directory",
            "lchownat absent: no such file or directory",
            "chmodat : empty path",
            "chmodat file/: not a directory",
        ]
    );

    scoped.chmod("inner", 0o640).unwrap();
    scoped.chtimes("inner", None, Some(at)).unwrap();
    scoped.lchown("planted", -1, -1).unwrap();

    let file = scoped.stat("file").unwrap();
    assert_eq!((file.perm(), file.mtime), (0o640, at), "a link inside the root is followed to its target");
    assert_eq!(perm(&outside.join("shadow")), 0o600, "nothing outside the root changes");
    unchanged(&outside.join("shadow"), "root:secret");
}

#[test]
fn a_symlink_names_any_target_and_is_never_followed_out() {
    let dir = TempDir::new();
    let scoped = Root::open(dir.path()).unwrap();

    scoped.mkdir("restored", 0o700).unwrap();
    scoped.symlink("/etc", "restored/etc").unwrap();
    scoped.symlink("../restored", "restored/up").unwrap();

    assert!(scoped.lstat("restored/etc").unwrap().is_link());
    assert_eq!(scoped.readlink("restored/etc").unwrap(), "/etc");
    assert_eq!(scoped.stat("restored/etc").unwrap_err().to_string(), "statat restored/etc: path escapes from parent");
    assert!(scoped.stat("restored/up").unwrap().is_dir(), "a link that stays inside is followed");

    let staged = scoped.open_root("restored").unwrap();
    assert_eq!(staged.name(), dir.join("restored"));
    assert_eq!(staged.read_dir(".").unwrap(), ["etc", "up"]);
    assert_eq!(staged.stat("up").unwrap_err().to_string(), "statat up: path escapes from parent");
}
