use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use gocompat::json::Value;
use modtest::{Failing, Passing};
use modules::Registry;
use sys::fake::FakeSys;
use time::Duration;

use crate::{Cli, Stream, catalog};

mod cli;
mod cli_backup;
mod cli_binary;
#[cfg(feature = "dev")]
mod cli_dev;
mod cli_dev_cmd;
mod cli_env;
mod cli_keys;
#[cfg(not(feature = "dev"))]
mod cli_license;
mod cli_migrate;
#[cfg(not(feature = "dev"))]
mod cli_release;
mod cli_resume;
mod cli_serve;
mod cli_uninstall;
mod contract_answers;
mod main_serve;

pub(crate) const HELLO: &str = r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#;

/// What a test writer collects: the bytes a stream received.
#[derive(Clone, Default)]
pub(crate) struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    pub fn bytes(&self) -> Vec<u8> {
        self.0.lock().unwrap().clone()
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes()).into_owned()
    }
}

impl Write for Captured {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);

        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The modules Go's tests register beside the catalogue.
fn test_catalog() -> Registry {
    let mut registry = catalog();

    registry.register(Passing { unit: "demo".to_string(), env_key: "DEMO_PASSWORD".to_string(), ..Passing::new("tool.demo") });
    registry.register(Failing {
        id: "db.broken".to_string(),
        fail_at: "install-package".to_string(),
        message: "E: Unable to locate package db-broken".to_string(),
        ..Failing::default()
    });

    registry
}

/// setupCLI: a fake machine, every path the binary writes under a temporary folder, an enrolled server, English.
pub(crate) struct Setup {
    pub fake: FakeSys,
    pub dir: tempfile::TempDir,
    env: Arc<Mutex<BTreeMap<String, String>>>,
    euid: Arc<AtomicU32>,
    terminal: Arc<AtomicBool>,
    cwd: Arc<Mutex<Option<String>>>,
    registry: Arc<Registry>,
}

pub(crate) struct Ran {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Setup {
    pub fn new() -> Setup {
        let setup = Setup {
            fake: FakeSys::new(),
            dir: tempfile::tempdir().unwrap(),
            env: Arc::default(),
            euid: Arc::new(AtomicU32::new(1000)),
            terminal: Arc::new(AtomicBool::new(false)),
            cwd: Arc::default(),
            registry: Arc::new(test_catalog()),
        };

        for (name, file) in [
            ("PUPITRE_REPORT_PATH", "report.json"),
            ("PUPITRE_LOG_PATH", "pupitre.log"),
            ("PUPITRE_INSTALL_PATH", "install.json"),
            ("PUPITRE_LOCK_PATH", "install.lock"),
            ("PUPITRE_PROJECTS_LOCK_PATH", "projects.lock"),
            ("PUPITRE_UPGRADE_LOCK_PATH", "upgrade.lock"),
            ("PUPITRE_KEYS_LOCK_PATH", "keys.lock"),
        ] {
            setup.set_env(name, &setup.path(file));
        }

        // The locale follows the shell: without this, a French laptop renders every phrase in French.
        setup.set_env("PUPITRE_LOCALE", "en");

        setup.enrol();

        setup
    }

    pub fn path(&self, name: &str) -> String {
        self.dir.path().join(name).to_string_lossy().into_owned()
    }

    pub fn set_env(&self, name: &str, value: &str) {
        self.env.lock().unwrap().insert(name.to_string(), value.to_string());
    }

    pub fn set_euid(&self, uid: u32) {
        self.euid.store(uid, Ordering::SeqCst);
    }

    pub fn set_terminal(&self, terminal: bool) {
        self.terminal.store(terminal, Ordering::SeqCst);
    }

    pub fn set_cwd(&self, dir: &str) {
        *self.cwd.lock().unwrap() = Some(dir.to_string());
    }

    pub fn enrol(&self) {
        let now = gocompat::time::now_local();
        let cache = license::Cache { state: "valid".to_string(), valid_until: now + Duration::hours(24), checked_at: now };

        self.put(platform::DEFAULT_TOKEN_PATH, b"jeton-de-serveur\n");
        self.put(license::DEFAULT_CACHE_PATH, &gocompat::json::marshal(&cache));
    }

    pub fn unenrol(&self) {
        let mut state = self.fake.lock();
        state.files.remove(platform::DEFAULT_TOKEN_PATH);
        state.files.remove(license::DEFAULT_CACHE_PATH);
    }

    pub fn put(&self, path: &str, content: &[u8]) {
        self.fake.lock().files.insert(path.to_string(), content.to_vec());
    }

    pub fn file(&self, path: &str) -> Option<String> {
        self.fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned())
    }

    pub fn cli(&self) -> Cli {
        let (env, euid, terminal, cwd) = (self.env.clone(), self.euid.clone(), self.terminal.clone(), self.cwd.clone());

        Cli {
            sys: Arc::new(self.fake.clone()),
            registry: self.registry.clone(),
            getenv: Arc::new(move |name| env.lock().unwrap().get(name).cloned().unwrap_or_default()),
            euid: Arc::new(move || euid.load(Ordering::SeqCst)),
            terminal: Arc::new(move || terminal.load(Ordering::SeqCst)),
            cwd: Arc::new(move || cwd.lock().unwrap().clone()),
        }
    }

    pub fn run(&self, args: &[&str]) -> Ran {
        self.run_with(args, b"")
    }

    pub fn run_with(&self, args: &[&str], stdin: &[u8]) -> Ran {
        let (stdout, stderr) = (Captured::default(), Captured::default());
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();

        let code = self.cli().run(&args, Box::new(Cursor::new(stdin.to_vec())), Stream::new(stdout.clone()), Stream::new(stderr.clone()));

        Ran { code, stdout: stdout.text(), stderr: stderr.text() }
    }

    pub fn serve_on(&self, lines: &[&str]) -> Vec<String> {
        let cli = self.cli();

        serve_lines(&cli.new_server(&cli.new_engine(), false), lines)
    }
}

pub(crate) fn serve_lines(server: &protocol::Server, lines: &[&str]) -> Vec<String> {
    let out = Captured::default();
    let input = format!("{}\n", lines.join("\n"));

    server.serve(Cursor::new(input.into_bytes()), Stream::new(out.clone())).unwrap();

    out.text().trim().split('\n').map(str::to_string).collect()
}

pub(crate) fn decode_response(line: &str) -> Value {
    let value = ::contract::decode(line.as_bytes()).unwrap_or_else(|error| panic!("decode {line}: {error}"));

    ::contract::validate("Response", &value).unwrap_or_else(|error| panic!("{line} violates Response: {error}"));

    value
}

pub(crate) fn error_code(line: &str) -> String {
    let response = decode_response(line);
    assert_eq!(response["ok"], false, "expected a failure, got {line}");

    response["error"]["code"].as_str().unwrap().to_string()
}
