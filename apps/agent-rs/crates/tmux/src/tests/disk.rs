use std::ffi::CString;
use std::fs;
use std::io::Write;
use std::os::unix::fs::symlink;
use std::process::{Command as Process, Stdio};

use sys::{Context, Real, Sys};

use crate::{JOURNAL_BYTES, Options, ROTATED_SUFFIX, mark, sink};

struct OnDisk;

impl Context for OnDisk {
    fn sys(&self) -> &dyn Sys {
        &Real
    }

    fn log(&self, _: &str) {}

    fn once(&self, _: &str, body: &mut dyn FnMut() -> sys::Result<()>) -> sys::Result<()> {
        body()
    }
}

fn me() -> String {
    let out = Process::new("id").arg("-un").output().unwrap();

    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn has_group(name: &str) -> bool {
    let name = CString::new(name).unwrap();

    // SAFETY: getgrnam reads a NUL-terminated name and returns null or a pointer into libc's static buffer, never kept.
    !unsafe { libc::getgrnam(name.as_ptr()) }.is_null()
}

#[test]
fn mark_never_follows_a_link_planted_in_the_journals() {
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }

    let home = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let logs = home.path().join(".pupitre/logs");
    let secret = outside.path().join("cron");

    fs::write(&secret, "root:secret\n").unwrap();
    fs::create_dir_all(logs.join("api")).unwrap();
    symlink(outside.path(), logs.join("web")).unwrap();
    symlink(&secret, logs.join("api/api.log")).unwrap();

    let options = Options { user: me(), log_dir: logs.to_string_lossy().into_owned(), ..Options::default() };

    assert!(mark(&OnDisk, &options, "web/web", "=== up ===").is_err(), "a project folder that is a link must be refused");
    assert!(mark(&OnDisk, &options, "api/api", "=== up ===").is_err(), "a journal that is a link must be refused");
    assert_eq!(fs::read_to_string(&secret).unwrap(), "root:secret\n", "the target must be left alone");
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1, "nothing may land where the link leads");

    if !has_group(&options.user) {
        return;
    }

    mark(&OnDisk, &options, "shop/shop", "=== up ===").unwrap();

    assert_eq!(fs::read_to_string(logs.join("shop/shop.log")).unwrap(), "\n=== up ===\n", "a journal of its own is marked");
}

fn gnu_split() -> bool {
    Process::new("split").arg("--version").output().is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains("GNU"))
}

#[test]
fn a_journal_is_rotated_past_its_size_without_losing_a_byte() {
    if !gnu_split() {
        return;
    }

    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("web's");
    let journal = folder.join("web.log");
    fs::create_dir_all(&folder).unwrap();
    fs::write(&journal, "\n=== pupitre up ===\n").unwrap();

    let mut output = Vec::new();
    while output.len() < 3 * JOURNAL_BYTES + JOURNAL_BYTES / 2 {
        output.extend_from_slice(b"GET /api/health 200 in 3ms, and some more words to fill the line\n");
    }

    let mut piped = Process::new("/bin/sh")
        .args(["-c", &sink(&journal.to_string_lossy())])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    piped.stdin.take().unwrap().write_all(&output).unwrap();
    assert!(piped.wait().unwrap().success());

    let current = fs::read(&journal).unwrap();
    let older = fs::read(format!("{}{ROTATED_SUFFIX}", journal.to_string_lossy())).unwrap();

    assert!(current.len() <= JOURNAL_BYTES && older.len() <= JOURNAL_BYTES, "journal {} bytes, older copy {}", current.len(), older.len());
    assert!(output.ends_with(&[older, current].concat()), "the two journals are the end of the output, in order, without a byte lost");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2, "nothing but the journal and its older copy");
}
