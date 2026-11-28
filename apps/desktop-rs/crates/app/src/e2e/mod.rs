//! The app's real stores and client stack against a throwaway server: `PUPITRE_E2E=1`, `HOME` inside
//! `PUPITRE_E2E_ROOT`, the platform at `PUPITRE_PLATFORM_URL` (local only), the rig's port in `PUPITRE_E2E_PORT`.

mod background;
mod story;
mod working;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{App, TestAppContext};
use platform::{Origins, PlatformAddress, is_local};

use crate::boot::{Plan, wire_runtime};
use crate::i18n::Locale;
use crate::memory::Memory;
use crate::runtime::secrets::Secrets;
use crate::stores::appearance::Appearance;

pub struct Trial {
    pub root: PathBuf,
    pub folder: PathBuf,
    pub platform: String,
    pub host: String,
    pub port: u32,
    pub container: String,
    pub password: String,
    pub home: PathBuf,
}

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is required"))
}

impl Trial {
    /// `None` outside an e2e run; otherwise every guard holds or the test stops before reaching anything.
    pub fn from_env() -> Option<Self> {
        if std::env::var("PUPITRE_E2E").ok().as_deref() != Some("1") {
            return None;
        }

        let root = PathBuf::from(required("PUPITRE_E2E_ROOT"));
        let home = PathBuf::from(required("HOME"));
        let platform = required("PUPITRE_PLATFORM_URL");
        let agent_platform = required("PUPITRE_AGENT_PLATFORM_URL");

        let canonical =
            |path: &PathBuf| std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());

        // HOME may be a short link to the scratch home: a Unix socket path holds 103 bytes at most.
        assert!(
            canonical(&home).starts_with(canonical(&root)),
            "HOME must resolve inside the trial root"
        );
        assert!(
            is_local(&platform),
            "the platform must be local: {platform}"
        );
        assert!(
            is_local(&agent_platform),
            "the agent's platform must be local"
        );

        Some(Self {
            home,
            folder: root.join("data"),
            root,
            platform,
            host: std::env::var("PUPITRE_E2E_HOST").unwrap_or_else(|_| "127.0.0.1".to_owned()),
            port: required("PUPITRE_E2E_PORT").parse().unwrap_or(22),
            container: required("PUPITRE_E2E_CONTAINER"),
            password: required("PUPITRE_E2E_PASSWORD"),
        })
    }

    pub fn note(&self, line: impl AsRef<str>) {
        let file = self.root.join("logs").join("e2e.log");

        if let Ok(mut out) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
        {
            let _ = writeln!(
                out,
                "{} {}",
                chrono::Local::now().format("%H:%M:%S%.3f"),
                line.as_ref()
            );
        }

        eprintln!("[e2e] {}", line.as_ref());
    }

    /// Every origin is a reserved name except the local fake: nothing can leave for the real platform.
    fn address(&self) -> PlatformAddress {
        PlatformAddress {
            packaged: false,
            origins: Origins {
                app: "https://platform.invalid".to_owned(),
                dev_tunnel: origin(&self.platform),
                dev_console: "http://localhost:9".to_owned(),
            },
            asked: Some(self.platform.clone()),
            asked_for_agent: Some(self.platform.clone()),
        }
    }
}

fn origin(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));

    format!("{scheme}://{}", rest.split('/').next().unwrap_or_default())
}

/// `boot::start` without the window: the memory and the looks, then `wire_runtime` as the app runs it.
pub fn boot(trial: &Trial, cx: &mut App) {
    std::fs::create_dir_all(&trial.folder).unwrap_or_else(|error| panic!("{error}"));
    ui::init(cx);
    cx.set_global(Memory::open(&trial.folder));
    Appearance::init(Locale::En, Some(Locale::En), cx);

    let plan = Plan::for_harness(
        trial.folder.clone(),
        trial.home.clone(),
        PathBuf::from("ssh"),
        Secrets::for_tests(),
        trial.address(),
    );

    wire_runtime(&plan, cx);
}

/// Real time against a test executor: every turn ticks what is runnable, then moves the fake clock with the wall's.
pub struct Pump {
    last: Instant,
}

impl Pump {
    pub fn new() -> Self {
        Self {
            last: Instant::now(),
        }
    }

    pub fn turn(&mut self, cx: &mut TestAppContext) {
        let executor = cx.executor();

        for _ in 0..5_000 {
            if !executor.tick() {
                break;
            }
        }

        std::thread::sleep(Duration::from_millis(5));

        let now = Instant::now();

        executor.advance_clock(now - self.last);
        self.last = now;
    }

    /// Turns until `done` holds; past `limit` the test fails naming what it waited for.
    pub fn until<T>(
        &mut self,
        cx: &mut TestAppContext,
        what: &str,
        limit: Duration,
        mut done: impl FnMut(&mut TestAppContext) -> Option<T>,
    ) -> (T, Duration) {
        let start = Instant::now();

        loop {
            self.turn(cx);

            if let Some(value) = done(cx) {
                return (value, start.elapsed());
            }

            assert!(
                start.elapsed() < limit,
                "timed out after {limit:?} waiting for {what}"
            );
        }
    }

    pub fn for_a_while(&mut self, cx: &mut TestAppContext, pause: Duration) {
        let start = Instant::now();

        while start.elapsed() < pause {
            self.turn(cx);
        }
    }
}

pub fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}
