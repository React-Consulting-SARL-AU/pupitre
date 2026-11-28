use std::os::unix::fs::MetadataExt;
use std::sync::atomic::{AtomicU32, Ordering};

pub struct TempDir(String);

impl TempDir {
    pub fn new() -> TempDir {
        static MADE: AtomicU32 = AtomicU32::new(0);

        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("pupitre-real-{}-{made}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();

        TempDir(std::fs::canonicalize(&path).unwrap().to_string_lossy().into_owned())
    }

    pub fn path(&self) -> &str {
        &self.0
    }

    pub fn join(&self, name: &str) -> String {
        format!("{}/{name}", self.0)
    }

    pub fn base(&self) -> String {
        self.0.rsplit('/').next().unwrap().to_string()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn me() -> String {
    let out = std::process::Command::new("id").arg("-un").output().unwrap();

    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// Skipped under root: root's own links are the trusted ones, so the test must plant them as another account.
pub fn plantable() -> Option<String> {
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("a link planted by root is one root may follow");
        return None;
    }

    Some(me())
}

pub fn plant(target: &str, link: &str) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

pub fn seed(path: &str, content: &str) {
    std::fs::write(path, content).unwrap();
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
}

pub fn unchanged(path: &str, want: &str) {
    let got = std::fs::read_to_string(path);

    assert!(got.as_deref().is_ok_and(|got| got == want), "{path} = {got:?}; it must be left alone");
}

pub fn perm(path: &str) -> u32 {
    std::fs::symlink_metadata(path).unwrap().mode() & 0o777
}
