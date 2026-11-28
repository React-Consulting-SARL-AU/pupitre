use std::collections::BTreeSet;
use std::io;
use std::sync::Arc;

use contract::ErrorCode;
use gocompat::json::Value;
use protocol::{Raw, Sink};
use sys::fake::FakeSys;
use sys::{Command, Entry, Node, Output, Sys};
use time::OffsetDateTime;

use super::*;

const SUDO_PATH: &str = "/usr/bin/sudo";
const EACCES: i32 = 13;

struct SealedSys {
    fake: FakeSys,
    sealed: BTreeSet<String>,
}

impl Sys for SealedSys {
    fn run(&self, cmd: Command) -> sys::Result<Output> {
        self.fake.run(cmd)
    }

    fn stream(&self, cmd: Command, emit: &mut dyn FnMut(&str)) -> sys::Result<()> {
        self.fake.stream(cmd, emit)
    }

    fn read_file(&self, path: &str) -> sys::Result<Vec<u8>> {
        if self.sealed.contains(path) {
            return Err(sys::Error::io("open", path, io::Error::from_raw_os_error(EACCES)));
        }

        self.fake.read_file(path)
    }

    fn read_file_in(&self, root: &str, rel: &str) -> sys::Result<Vec<u8>> {
        self.fake.read_file_in(root, rel)
    }

    fn list_in(&self, root: &str, rel: &str) -> sys::Result<Vec<Node>> {
        self.fake.list_in(root, rel)
    }

    fn stat_in(&self, root: &str, rel: &str) -> sys::Result<Node> {
        self.fake.stat_in(root, rel)
    }

    fn write_file_in(&self, root: &str, rel: &str, owner: &str, data: &[u8]) -> sys::Result<()> {
        self.fake.write_file_in(root, rel, owner, data)
    }

    fn mkdir_in(&self, root: &str, rel: &str, owner: &str) -> sys::Result<()> {
        self.fake.mkdir_in(root, rel, owner)
    }

    fn rename_in(&self, root: &str, from: &str, to: &str) -> sys::Result<()> {
        self.fake.rename_in(root, from, to)
    }

    fn remove_in(&self, root: &str, rel: &str, recursive: bool) -> sys::Result<()> {
        self.fake.remove_in(root, rel, recursive)
    }

    fn create_in(&self, root: &str, rel: &str, owner: &str) -> sys::Result<Box<dyn io::Write + Send>> {
        self.fake.create_in(root, rel, owner)
    }

    fn read_dir(&self, path: &str) -> sys::Result<Vec<Entry>> {
        self.fake.read_dir(path)
    }

    fn write_file(&self, path: &str, data: &[u8], mode: u32) -> sys::Result<()> {
        self.fake.write_file(path, data, mode)
    }

    fn append_file(&self, path: &str, data: &[u8], owner: &str) -> sys::Result<()> {
        self.fake.append_file(path, data, owner)
    }

    fn stat(&self, path: &str) -> sys::Result<(i64, OffsetDateTime)> {
        self.fake.stat(path)
    }

    fn remove(&self, path: &str) -> sys::Result<()> {
        self.fake.remove(path)
    }

    fn exists(&self, path: &str) -> sys::Result<bool> {
        self.fake.exists(path)
    }

    fn chown(&self, path: &str, user: &str, group: &str) -> sys::Result<()> {
        self.fake.chown(path, user, group)
    }

    fn owner(&self, path: &str) -> sys::Result<String> {
        self.fake.owner(path)
    }

    fn mkdir_all(&self, path: &str, mode: u32) -> sys::Result<()> {
        self.fake.mkdir_all(path, mode)
    }

    fn signal(&self, pid: i32, owner: &str, signal: i32) -> sys::Result<()> {
        self.fake.signal(pid, owner, signal)
    }
}

#[derive(Debug, PartialEq)]
struct LocalCaller;

impl Caller for LocalCaller {
    fn call(&self, _: &str, _: &Value, _: Option<Sink>) -> Result<Raw, protocol::Error> {
        Ok(gocompat::json::null())
    }
}

struct Elevator {
    fake: FakeSys,
    elevation: Elevation,
}

fn elevator(sealed: &[&str]) -> Elevator {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.files.insert(platform::DEFAULT_TOKEN_PATH.into(), b"jeton-de-serveur\n".to_vec());
        state.files.insert(license::DEFAULT_CACHE_PATH.into(), b"{}\n".to_vec());
    }

    let machine = SealedSys { fake: fake.clone(), sealed: sealed.iter().map(|path| path.to_string()).collect() };

    let elevation = Elevation {
        sys: Arc::new(machine),
        state: vec![platform::DEFAULT_TOKEN_PATH.into(), license::DEFAULT_CACHE_PATH.into()],
        euid: Arc::new(|| 1000),
        look_path: Arc::new(|name| Ok(format!("/usr/bin/{name}"))),
        launch: Arc::new(|_| Err(io::Error::other("not launched in this test"))),
    };

    Elevator { fake, elevation }
}

fn local(elevation: &Elevation) -> Result<Elevated<LocalCaller>, protocol::Error> {
    elevation.caller(|| LocalCaller, "1.2.0")
}

#[test]
fn a_sealed_machine_is_asked_of_the_server_sudo_runs() {
    for sealed in [platform::DEFAULT_TOKEN_PATH, license::DEFAULT_CACHE_PATH] {
        let held = elevator(&[sealed]);

        match local(&held.elevation) {
            Ok(Elevated::Remote(remote)) => assert!(remote.sudo == SUDO_PATH && remote.version == "1.2.0", "{sealed}"),
            Ok(Elevated::Local(_)) => panic!("{sealed}: stayed local"),
            Err(error) => panic!("{sealed}: {error}"),
        }
    }
}

#[test]
fn elevation_leaves_alone_what_it_cannot_help() {
    let mut root = elevator(&[platform::DEFAULT_TOKEN_PATH]);
    root.elevation.euid = Arc::new(|| 0);

    assert!(matches!(local(&root.elevation), Ok(Elevated::Local(LocalCaller))), "root went through sudo");

    // An absent token is an unenrolled machine: root would read no more than this account does.
    let unenrolled = elevator(&[]);
    unenrolled.fake.lock().files.remove(platform::DEFAULT_TOKEN_PATH);

    assert!(matches!(local(&unenrolled.elevation), Ok(Elevated::Local(LocalCaller))), "an absent token is not a refused one");
}

#[test]
fn elevation_says_so_when_it_cannot_become_root() {
    i18n::isolated(|| {
        let mut no_sudo = elevator(&[platform::DEFAULT_TOKEN_PATH]);
        no_sudo.elevation.look_path = Arc::new(|_| Err(io::Error::from(io::ErrorKind::NotFound)));

        match local(&no_sudo.elevation) {
            Err(refusal) => {
                assert_eq!(refusal.code, ErrorCode::LicenseRequired);
                assert_eq!(refusal.fix, i18n::t!("devcli.elevate.root.fix"));
            }
            Ok(_) => panic!("elevated without sudo"),
        }
    });
}
