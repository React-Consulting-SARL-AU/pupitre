use std::io::Write;
use std::os::unix::fs::MetadataExt;

use sys::{Command, Real, Sys};

use super::support::{TempDir, plant, plantable, seed, unchanged};

#[test]
fn real_writes_refuse_a_folder_link_planted_on_the_way() {
    let Some(me) = plantable() else {
        return;
    };

    let (home, outside) = (TempDir::new(), TempDir::new());
    seed(&outside.join("shadow"), "root:secret");
    plant(outside.path(), &home.join(".ssh"));

    let through = |name: &str| home.join(&format!(".ssh/{name}"));

    let refused = Real.write_file(&through("authorized_keys"), b"ssh-ed25519 AAAA", 0o600).unwrap_err();
    assert_eq!(refused.to_string(), format!("open {}: link another account could have planted", home.join(".ssh")));

    assert!(Real.append_file(&through("web.log"), b"line\n", &me).is_err(), "AppendFile must not go through a planted link");
    assert!(Real.chown(&through("shadow"), &me, "").is_err(), "Chown must not go through a planted link");
    assert!(Real.mkdir_all(&through("sub/deeper"), 0o755).is_err(), "MkdirAll must not go through a planted link");
    assert!(Real.remove(&through("shadow")).is_err(), "Remove must not go through a planted link");

    unchanged(&outside.join("shadow"), "root:secret");
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 1, "nothing may land where the link leads");
}

#[test]
fn real_append_file_refuses_a_link_or_a_folder_at_the_path() {
    let Some(me) = plantable() else {
        return;
    };

    let (dir, elsewhere) = (TempDir::new(), TempDir::new());
    let secret = elsewhere.join("shadow");
    seed(&secret, "root:secret");
    plant(&secret, &dir.join("web.log"));

    let refused = Real.append_file(&dir.join("web.log"), b"line\n", &me).unwrap_err();
    assert_eq!(refused.to_string(), "open web.log: too many levels of symbolic links");
    unchanged(&secret, "root:secret");

    std::fs::create_dir(dir.join("folder.log")).unwrap();
    let folder = Real.append_file(&dir.join("folder.log"), b"line\n", "").unwrap_err();
    assert_eq!(folder.to_string(), "open folder.log: invalid argument");
}

#[test]
fn real_reads_of_a_users_file_refuse_a_link_at_the_path() {
    if plantable().is_none() {
        return;
    }

    let (dir, elsewhere) = (TempDir::new(), TempDir::new());
    let secret = elsewhere.join("shadow");
    seed(&secret, "root:secret");
    let link = dir.join("dump.sql");
    plant(&secret, &link);

    let read = Real.run(Command { stdin_path: link.clone(), ..Command::new(&["cat"]) });
    assert!(
        read.as_ref().is_err_and(|error| !error.to_string().contains("secret")),
        "a standard input must not be opened through a link: {read:?}"
    );

    let ranged = Real.ranged().unwrap();
    assert!(ranged.read_tail(&link, 64).is_err(), "ReadTail must not read through a link");
    assert!(ranged.read_from(&link, 0).is_err(), "ReadFrom must not read through a link");

    plant(elsewhere.path(), &dir.join("logs"));
    assert!(ranged.read_tail(&dir.join("logs/shadow"), 64).is_err(), "ReadTail must not read through a folder link");
}

#[test]
fn real_write_file_replaces_a_link_at_the_path_and_leaves_its_target() {
    if plantable().is_none() {
        return;
    }

    let (dir, elsewhere) = (TempDir::new(), TempDir::new());
    let secret = elsewhere.join("shadow");
    seed(&secret, "root:secret");
    plant(&secret, &dir.join(".zshrc"));

    Real.write_file(&dir.join(".zshrc"), b"export A=1\n", 0o644).unwrap();

    unchanged(&secret, "root:secret");
    unchanged(&dir.join(".zshrc"), "export A=1\n");
}

#[test]
fn real_create_in_streams_a_new_file_for_its_owner_inside_the_root() {
    let Some(me) = plantable() else {
        return;
    };

    let home = TempDir::new();
    std::fs::create_dir(home.join("dumps")).unwrap();
    seed(&home.join("dumps/shop.sql"), "an older dump");

    let mut out = Real.create_in(home.path(), "dumps/shop.sql", &me).unwrap();
    out.write_all(b"CREATE TABLE t;\n").unwrap();
    drop(out);

    unchanged(&home.join("dumps/shop.sql"), "CREATE TABLE t;\n");
    assert_eq!(std::fs::symlink_metadata(home.join("dumps/shop.sql")).unwrap().mode() & 0o777, 0o600, "a dump is its owner's alone");
}

#[test]
fn real_create_in_file_syncs_and_reports_its_close() {
    let Some(me) = plantable() else {
        return;
    };

    let home = TempDir::new();
    std::fs::create_dir(home.join("redis")).unwrap();

    let mut out = Real.create_in_file(home.path(), "redis/dump.rdb.restoring", &me).unwrap();
    out.write_all(b"REDIS0011").unwrap();
    out.sync_all().unwrap();
    out.close().unwrap();

    unchanged(&home.join("redis/dump.rdb.restoring"), "REDIS0011");
    assert_eq!(std::fs::symlink_metadata(home.join("redis/dump.rdb.restoring")).unwrap().mode() & 0o777, 0o600);

    let refused = Real.create_in_file(home.path(), "absent/dump.rdb", &me).err().expect("a missing folder is refused");
    assert_eq!(refused.to_string(), "openat absent: no such file or directory");
}

#[test]
fn real_create_in_never_writes_through_a_link() {
    let Some(me) = plantable() else {
        return;
    };

    let (home, outside) = (TempDir::new(), TempDir::new());
    let secret = outside.join("cron");
    seed(&secret, "root:secret");
    std::fs::create_dir(home.join("dumps")).unwrap();
    plant(&secret, &home.join("dumps/shop.sql"));

    let mut out = Real.create_in(home.path(), "dumps/shop.sql", &me).unwrap();
    out.write_all(b"dump").unwrap();
    drop(out);

    unchanged(&secret, "root:secret");
    unchanged(&home.join("dumps/shop.sql"), "dump");

    let moved = TempDir::new();
    plant(outside.path(), &moved.join("dumps"));

    let refused = Real.create_in(moved.path(), "dumps/other.sql", &me).err().expect("a folder that leads out of the root must be refused");
    assert_eq!(refused.to_string(), "openat dumps: path escapes from parent");
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 1, "nothing may land where the folder link leads");
}
