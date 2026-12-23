use std::sync::Arc;

use contract::{ErrorCode, License};
use i18n::t;
use modules::{ContextOptions, Engine, Registry};
use sys::Sys;
use time::{Duration, OffsetDateTime};

mod agents;
mod commands;
mod completions;
mod cpu;
mod detect;
mod environment;
mod files;
mod git;
mod holders;
mod hosts;
mod machine;
mod monorepo;
mod moves;
mod processes;
mod projects;
mod redact;
mod resume;
mod runtimes;
mod secret;
mod service;
mod snapshot;
mod system;

pub use agents::AgentSession;
pub use commands::register_commands;
pub use detect::DetectOptions;
pub use files::{FileContent, chunk_file};
pub use git::same_repository;
pub use machine::machine;
pub use processes::{KILL_GRACE, SESSION_IDLE};
pub use projects::{ALL, Declared, ProcessRequest, UpdatePatch};

pub const DOMAIN_KEY: &str = sys::env::DOMAIN_KEY;

/// A second install, sync or pull answers busy instead of racing the first in the same directories.
pub const DEFAULT_INSTALL_LOCK: &str = "/var/lib/pupitre/project-install.lock";

pub const DEFAULT_GIT_TIMEOUT: Duration = Duration::seconds(30);

/// Holders of the registry lock release it within milliseconds.
const REGISTRY_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

pub type Result<T> = std::result::Result<T, modules::Error>;

pub type Clock = Arc<dyn Fn() -> OffsetDateTime + Send + Sync>;

pub type Sleep = Arc<dyn Fn(Duration) + Send + Sync>;

/// Runs a module action under the run lock and license, the same door the engine's install takes.
pub type ModuleCommand = Arc<dyn Fn(&str, &mut dyn FnMut(&modules::Context) -> modules::Result<()>) -> modules::Result<()> + Send + Sync>;

#[derive(Clone, Default)]
pub struct FollowOptions {
    pub interval: Duration,
    pub limit: Duration,
    /// None outside tests: a real follow waits on a timer it can leave the moment the channel is cut.
    pub sleep: Option<Sleep>,
}

impl FollowOptions {
    fn resolved(mut self) -> FollowOptions {
        if self.interval.is_zero() {
            self.interval = Duration::milliseconds(250);
        }

        if self.limit.is_zero() {
            self.limit = Duration::milliseconds(contract::FOLLOW.limit_ms);
        }

        self
    }
}

#[derive(Clone, Default)]
pub struct Options {
    /// None runs on the machine itself.
    pub sys: Option<Arc<dyn Sys>>,
    pub now: Option<Clock>,
    pub registry: Option<Arc<Registry>>,
    pub license: Option<Arc<dyn Fn() -> License + Send + Sync>>,
    pub agent_version: String,
    pub paths: registry::Paths,
    pub tmux: tmux::Options,
    /// Each channel is its own process, so only a file lock spans them; empty means no lock, which the tests rely on.
    pub install_lock: String,
    pub install_path: String,
    /// Modules installed without their settings: the one thing a module cannot tell of itself.
    pub deferred: Option<Arc<dyn Fn() -> Vec<String> + Send + Sync>>,
    pub command: Option<ModuleCommand>,
    pub follow: FollowOptions,
    pub detect: DetectOptions,
    pub self_pid: Option<Arc<dyn Fn() -> i64 + Send + Sync>>,
    pub sleep: Option<Sleep>,
    pub git_timeout: Duration,
}

pub(crate) struct Settings {
    pub sys: Arc<dyn Sys>,
    pub now: Clock,
    pub registry: Option<Arc<Registry>>,
    pub license: Option<Arc<dyn Fn() -> License + Send + Sync>>,
    pub agent_version: String,
    pub paths: registry::Paths,
    pub tmux: tmux::Options,
    pub install_lock: String,
    pub install_path: String,
    pub deferred: Option<Arc<dyn Fn() -> Vec<String> + Send + Sync>>,
    pub command: Option<ModuleCommand>,
    pub follow: FollowOptions,
    pub detect: detect::Detect,
    pub self_pid: Arc<dyn Fn() -> i64 + Send + Sync>,
    pub sleep: Sleep,
    pub git_timeout: Duration,
}

pub struct Reader {
    pub(crate) options: Settings,
    journal: Option<modules::Context>,
    silent: Silent,
    pub(crate) markers: processes::Markers,
    pub(crate) cpu: cpu::Meter,
}

impl Reader {
    pub fn new(options: Options) -> Reader {
        let sys = options.sys.unwrap_or_else(|| Arc::new(sys::Real));
        let now = options.now.unwrap_or_else(|| Arc::new(OffsetDateTime::now_utc));

        let mut tmux = options.tmux;
        if tmux.now.is_none() {
            tmux.now = Some(now.clone());
        }
        let tmux = tmux.resolved();

        let git_timeout = if options.git_timeout.is_zero() { DEFAULT_GIT_TIMEOUT } else { options.git_timeout };

        Reader {
            options: Settings {
                sys: sys.clone(),
                now,
                registry: options.registry,
                license: options.license,
                agent_version: options.agent_version,
                paths: options.paths,
                detect: options.detect.resolved(&tmux.user),
                tmux,
                install_lock: options.install_lock,
                install_path: options.install_path,
                deferred: options.deferred,
                command: options.command,
                follow: options.follow.resolved(),
                self_pid: options.self_pid.unwrap_or_else(|| Arc::new(|| i64::from(std::process::id()))),
                sleep: options.sleep.unwrap_or_else(|| Arc::new(|delay: Duration| std::thread::sleep(delay.unsigned_abs()))),
                git_timeout,
            },
            journal: None,
            silent: Silent { sys },
            markers: processes::Markers::default(),
            cpu: cpu::Meter::default(),
        }
    }

    pub fn from_engine(engine: &Arc<Engine>, mut options: Options) -> Reader {
        if options.sys.is_none() {
            options.sys = Some(engine.sys.clone());
        }

        if options.now.is_none() {
            options.now = engine.now.clone();
        }

        if options.registry.is_none() {
            options.registry = Some(engine.registry.clone());
        }

        if options.license.is_none() {
            options.license = engine.license.clone();
        }

        if options.agent_version.is_empty() {
            options.agent_version = engine.agent_version.clone();
        }

        if options.install_path.is_empty() {
            options.install_path = engine.install_path.clone();
        }

        if options.deferred.is_none() {
            let engine = engine.clone();
            options.deferred = Some(Arc::new(move || engine.deferred()));
        }

        if options.command.is_none() {
            let engine = engine.clone();
            options.command = Some(Arc::new(move |id, body| engine.command(id, None, |ctx| body(ctx))));
        }

        Reader::new(options)
    }

    /// One journal per session: serve is long-lived, and reopening the log on every snapshot would leak a descriptor a second.
    pub fn with_journal(mut self, log_path: &str) -> Reader {
        let manifest = contract::Manifest { id: "pupitred".to_string(), ..contract::Manifest::default() };

        self.journal = Some(modules::Context::new(ContextOptions {
            now: Some(self.options.now.clone()),
            log_path: log_path.to_string(),
            ..ContextOptions::new(self.options.sys.clone(), manifest)
        }));

        self
    }

    pub fn now(&self) -> OffsetDateTime {
        (self.options.now)()
    }

    pub(crate) fn self_pid(&self) -> i64 {
        (self.options.self_pid)()
    }

    pub(crate) fn sleep(&self, delay: Duration) {
        (self.options.sleep)(delay);
    }

    pub(crate) fn ctx(&self) -> &dyn sys::Context {
        match &self.journal {
            Some(journal) => journal,
            None => &self.silent,
        }
    }

    pub(crate) fn projects_root(&self) -> String {
        self.options.paths.resolved().projects
    }

    pub(crate) fn registry(&self) -> registry::File {
        registry::File::load(self.ctx(), &self.options.paths)
    }

    pub(crate) fn hold(&self) -> Result<sys::lock::Held> {
        match sys::lock::hold(&self.options.paths.lock, REGISTRY_WAIT) {
            Err(error) if sys::lock::is_held(&error) => {
                Err(protocol::Error::new(ErrorCode::Busy, t!("state.registry.busy")).with_fix(t!("state.registry.busy.fix")).into())
            }
            held => Ok(held?),
        }
    }

    pub(crate) fn deferred(&self) -> Vec<String> {
        self.options.deferred.as_ref().map(|deferred| deferred()).unwrap_or_default()
    }

    pub(crate) fn domain(&self) -> String {
        sys::env::get(self.ctx(), DOMAIN_KEY).ok().flatten().unwrap_or_default()
    }

    pub(crate) fn license(&self) -> License {
        self.options.license.as_ref().map_or(License::Dev, |license| license())
    }
}

struct Silent {
    sys: Arc<dyn Sys>,
}

impl sys::Context for Silent {
    fn sys(&self) -> &dyn Sys {
        self.sys.as_ref()
    }

    fn log(&self, _: &str) {}

    fn once(&self, _: &str, body: &mut dyn FnMut() -> sys::Result<()>) -> sys::Result<()> {
        body()
    }
}

pub(crate) fn bad(message: String, fix: String) -> modules::Error {
    protocol::Error::new(ErrorCode::BadRequest, message).with_fix(fix).into()
}

/// The registry's refusal reaches the app as worded, so it travels as the protocol error it wraps.
pub(crate) fn unwrapped(error: registry::Error) -> modules::Error {
    match error {
        registry::Error::Refused(refusal) => refusal.into(),
        registry::Error::Sys(failure) => failure.into(),
    }
}

pub(crate) fn tmux_unwrapped(error: tmux::Error) -> modules::Error {
    match error {
        tmux::Error::Refused(refusal) => refusal.into(),
        tmux::Error::Sys(failure) => failure.into(),
    }
}

#[cfg(test)]
mod tests;
