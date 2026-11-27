use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

use tempfile::TempDir;

use super::*;
use crate::fake::{FakeSys, SysContext};
use crate::{Real, Sys};

#[test]
fn write_atomic_same_exists_remove() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);
    let path = "/etc/redis/pupitre.conf";

    assert!(!exists(&ctx, path) && !same(&ctx, path, b"x"), "absent file reported present");

    write_atomic(&ctx, path, b"bind 127.0.0.1\n", 0o640).unwrap();

    assert!(
        exists(&ctx, path) && same(&ctx, path, b"bind 127.0.0.1\n") && !same(&ctx, path, b"other"),
        "exists/same answer wrong after write"
    );
    assert_eq!(fake.lock().modes[path], 0o640);
    assert_eq!(read(&ctx, path).unwrap(), b"bind 127.0.0.1\n");
    assert_eq!(ctx.output(), ["write /etc/redis/pupitre.conf (640)"]);

    assert!(remove(&ctx, path).unwrap());
    assert!(!remove(&ctx, path).unwrap());
}

#[test]
fn same_at_wants_the_mode_too() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);
    let path = "/etc/pupitre/install.json";

    fake.lock().write_file(path, b"{}", 0o644).unwrap();

    assert!(same_at(&ctx, path, b"{}", 0o644));
    assert!(!same_at(&ctx, path, b"{}", 0o600), "a file left too readable is not yet the one to write");
}

#[test]
fn ensure_line_appends_once() {
    let fake = FakeSys::new();
    fake.lock().files.insert("/etc/redis/redis.conf".into(), b"port 6379".to_vec());
    let ctx = SysContext::new(&fake);

    assert!(ensure_line(&ctx, "/etc/redis/redis.conf", "include /etc/redis/pupitre.conf").unwrap());
    assert_eq!(fake.lock().files["/etc/redis/redis.conf"], b"port 6379\ninclude /etc/redis/pupitre.conf\n");

    assert!(!ensure_line(&ctx, "/etc/redis/redis.conf", "include /etc/redis/pupitre.conf").unwrap());

    assert!(ensure_line(&ctx, "/etc/new.conf", "first").unwrap());
    assert_eq!(fake.lock().files["/etc/new.conf"], b"first\n");
}

#[test]
fn chown_names_owner_and_group() {
    let fake = FakeSys::new();
    fake.lock().files.insert("/etc/redis/pupitre.conf".into(), b"x".to_vec());
    let ctx = SysContext::new(&fake);

    chown(&ctx, "/etc/redis/pupitre.conf", "root", "redis").unwrap();
    assert_eq!(fake.lock().owners["/etc/redis/pupitre.conf"], "root:redis");

    assert!(chown(&ctx, "/nope", "root", "root").is_err(), "chown of an absent file must fail");
}

#[test]
fn ensure_block_appends_then_replaces() {
    let fake = FakeSys::new();
    let path = "/home/dev/.zshrc";
    fake.lock().files.insert(path.into(), b"alias ll='ls -l'".to_vec());
    let ctx = SysContext::new(&fake);

    assert!(ensure_block(&ctx, path, "core.system", b"export A=1").unwrap());

    let want = "alias ll='ls -l'\n# >>> pupitre core.system >>>\nexport A=1\n# <<< pupitre core.system <<<\n";
    assert_eq!(String::from_utf8_lossy(&fake.lock().files[path]), want);
    assert!(has_block(&ctx, path, "core.system"));
    assert_eq!(read_block(&ctx, path, "core.system"), Some(b"export A=1\n".to_vec()));

    assert!(!ensure_block(&ctx, path, "core.system", b"export A=1\n").unwrap());

    fake.lock().files.get_mut(path).unwrap().extend_from_slice(b"alias gs='git status'\n");
    assert!(ensure_block(&ctx, path, "core.system", b"export A=2").unwrap());

    let want = "alias ll='ls -l'\n# >>> pupitre core.system >>>\nexport A=2\n# <<< pupitre core.system <<<\nalias gs='git status'\n";
    assert_eq!(String::from_utf8_lossy(&fake.lock().files[path]), want);

    assert!(!has_block(&ctx, "/absent", "core.system"));
}

#[test]
fn remove_block_takes_the_markers_with_it() {
    let fake = FakeSys::new();
    let path = "/home/dev/.zshrc";
    fake.lock()
        .files
        .insert(path.into(), b"alias a=1\n# >>> pupitre core.system >>>\nexport A=1\n# <<< pupitre core.system <<<\nalias b=2\n".to_vec());
    let ctx = SysContext::new(&fake);

    assert!(remove_block(&ctx, path, "core.system").unwrap());
    assert_eq!(fake.lock().files[path], b"alias a=1\nalias b=2\n");

    assert!(!remove_block(&ctx, path, "core.system").unwrap());
    assert!(!remove_block(&ctx, "/absent", "core.system").unwrap());
}

#[test]
fn mkdir_owned_hands_over_only_what_it_created() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.dirs.insert("/home/dev".into());
        state.owners.insert("/home/dev".into(), "dev:dev".into());
    }
    let ctx = SysContext::new(&fake);

    mkdir_owned(&ctx, "/home/dev/.local/bin", "dev", "dev", 0o755).unwrap();

    {
        let state = fake.lock();
        for made in ["/home/dev/.local", "/home/dev/.local/bin"] {
            assert!(state.dirs.contains(made), "{made} must exist");
            assert_eq!(state.owners[made], "dev:dev", "{made}");
        }

        assert!(!state.owners.contains_key("/home"), "a folder that already existed must keep its owner");
    }

    mkdir_owned(&ctx, "/home/dev/.local/bin", "dev", "dev", 0o755).unwrap();
}

#[test]
fn ensure_owned_gives_a_root_tree_back_to_its_user() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.dirs.extend(["/home/dev".to_string(), "/home/dev/.local".to_string(), "/home/dev/.local/share/mise".to_string()]);
        state.files.insert("/home/dev/.local/share/mise/config.toml".into(), Vec::new());
        state.files.insert("/home/dev/.local/bin/mise".into(), b"elf".to_vec());
        state.owners.insert("/home/dev/.local/bin/mise".into(), "dev:dev".into());
    }
    let ctx = SysContext::new(&fake);

    assert!(ensure_owned(&ctx, "/home/dev/.local", "dev", "dev", 0o755).unwrap());

    for path in [
        "/home/dev/.local",
        "/home/dev/.local/share",
        "/home/dev/.local/share/mise",
        "/home/dev/.local/share/mise/config.toml",
        "/home/dev/.local/bin",
    ] {
        assert_eq!(fake.lock().owners.get(path).map(String::as_str), Some("dev:dev"), "{path}");
    }

    assert!(!ensure_owned(&ctx, "/home/dev/.local", "dev", "dev", 0o755).unwrap(), "second pass");

    assert!(ensure_owned(&ctx, "/home/dev/.config", "dev", "dev", 0o700).unwrap());

    let state = fake.lock();
    assert_eq!(state.owners["/home/dev/.config"], "dev:dev");
    assert_eq!(state.modes["/home/dev/.config"], 0o700);
}

#[test]
fn tail_and_from_fall_back_on_the_whole_file() {
    let fake = FakeSys::new();
    fake.lock().files.insert("/home/dev/.pupitre/logs/web/web.log".into(), b"one\ntwo\nthree\n".to_vec());
    let ctx = SysContext::new(&fake);

    assert_eq!(tail(&ctx, "/home/dev/.pupitre/logs/web/web.log", 6).unwrap(), b"three\n");
    assert_eq!(from(&ctx, "/home/dev/.pupitre/logs/web/web.log", 4).unwrap(), b"two\nthree\n");
    assert_eq!(from(&ctx, "/home/dev/.pupitre/logs/web/web.log", 40).unwrap(), b"one\ntwo\nthree\n", "past the size");
}

struct OnDisk;

impl Context for OnDisk {
    fn sys(&self) -> &dyn Sys {
        &Real
    }

    fn log(&self, _: &str) {}

    fn once(&self, _: &str, body: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        body()
    }
}

/// A folder of its own, named without the links the system's temporary folder may sit behind.
fn folder() -> (TempDir, String) {
    let made = TempDir::new().unwrap();
    let resolved = fs::canonicalize(made.path()).unwrap().to_string_lossy().into_owned();

    (made, resolved)
}

const PLANTED: &str = "# >>> pupitre system >>>\nroot:$6$secret\n# <<< pupitre system <<<\n";

#[test]
fn a_block_never_reads_nor_writes_through_a_link_leaving_its_folder() {
    let (_home_folder, home) = folder();
    let (_other_folder, other) = folder();

    if fs::metadata(&home).unwrap().uid() == 0 {
        return;
    }

    let shadow = format!("{other}/shadow");
    fs::write(&shadow, PLANTED).unwrap();
    fs::set_permissions(&shadow, fs::Permissions::from_mode(0o600)).unwrap();

    let zshrc = format!("{home}/.zshrc");
    symlink(&shadow, &zshrc).unwrap();

    let me = Real.owner(&home).unwrap();
    let ctx = OnDisk;

    assert!(
        ensure_block(&ctx, &zshrc, "system", b"export PATH=$HOME/.local/bin:$PATH\n").is_err(),
        "a block edit must refuse a link that leaves its folder"
    );
    assert!(remove_block(&ctx, &zshrc, "system").is_err(), "a block removal must refuse a link that leaves its folder");
    assert_eq!(read_block(&ctx, &zshrc, "system"), None, "a block must not be read through the link");
    assert!(!has_block(&ctx, &zshrc, "system"), "a block must not be found through the link");

    chown(&ctx, &zshrc, &me, "").unwrap();

    assert_eq!(fs::read_to_string(&shadow).unwrap(), PLANTED, "the target must be left alone");
    assert!(fs::symlink_metadata(&zshrc).unwrap().file_type().is_symlink(), "the link must stay a link");
}

#[test]
fn a_block_goes_through_a_link_that_stays_in_its_folder() {
    let (_home_folder, home) = folder();

    fs::write(format!("{home}/.zshrc.local"), "alias ll='ls -l'\n").unwrap();

    let zshrc = format!("{home}/.zshrc");
    symlink(".zshrc.local", &zshrc).unwrap();

    assert!(ensure_block(&OnDisk, &zshrc, "system", b"export A=1\n").unwrap());

    let joined = fs::read_to_string(&zshrc).unwrap();
    assert!(
        joined.starts_with("alias ll='ls -l'\n# >>> pupitre system >>>\nexport A=1\n"),
        "the block joins what the link led to: {joined:?}"
    );
}
