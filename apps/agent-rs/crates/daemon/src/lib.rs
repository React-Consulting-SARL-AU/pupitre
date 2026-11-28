use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use contract::{BackupBeat, License, Manifest};
use gocompat::context::Context as Channel;
use keys::Key;
use license::Resolver;
use modules::{Clock, ContextOptions};
use platform::{Client, Enrollment, Heartbeat, StoreError};
use sys::Sys;
use time::OffsetDateTime;

mod authorized;
mod commands;
mod run;

pub use commands::register_commands;

pub const DEFAULT_STATE_INTERVAL: Duration = Duration::from_secs(30);
pub const DEFAULT_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5 * 60);
pub const DEFAULT_KEYS_PATH: &str = keys::DEFAULT_PATH;
pub const DEFAULT_KEYS_OWNER: &str = "dev";
pub const DEFAULT_HOST_KEY_PATH: &str = "/etc/ssh/ssh_host_ed25519_key.pub";

pub type Euid = Arc<dyn Fn() -> u32 + Send + Sync>;

pub type Refresh = Arc<dyn Fn() -> modules::Result<()> + Send + Sync>;

pub trait Backups: Send + Sync {
    /// Must return without holding the daemon loop.
    fn turn(&self);
    fn beat(&self) -> Option<BackupBeat>;
}

/// Empty paths, zero intervals and absent hooks take the defaults.
#[derive(Clone)]
pub struct Options {
    pub sys: Arc<dyn Sys>,
    pub now: Option<Clock>,
    pub platform: Client,
    pub license: Option<Arc<Resolver>>,
    pub reader: Option<Arc<state::Reader>>,
    pub agent_version: String,
    pub arch: String,
    pub token_path: String,
    pub base_url_path: String,
    pub server_id_path: String,
    pub backups: Option<Arc<dyn Backups>>,
    pub keys_path: String,
    pub keys_owner: String,
    pub signers_path: String,
    /// Shared with every process that rewrites the signers or the block; empty takes no lock.
    pub keys_lock: String,
    pub euid: Option<Euid>,
    pub host_key_path: String,
    pub log_path: String,
    pub state_interval: Duration,
    pub heartbeat_interval: Duration,
    /// Lays at start what this binary ships to the installed modules; None runs nothing.
    pub refresh: Option<Refresh>,
}

impl Options {
    pub fn new(sys: Arc<dyn Sys>) -> Options {
        Options {
            sys,
            now: None,
            platform: Client::default(),
            license: None,
            reader: None,
            agent_version: String::new(),
            arch: String::new(),
            token_path: String::new(),
            base_url_path: String::new(),
            server_id_path: String::new(),
            backups: None,
            keys_path: String::new(),
            keys_owner: String::new(),
            signers_path: String::new(),
            keys_lock: String::new(),
            euid: None,
            host_key_path: String::new(),
            log_path: String::new(),
            state_interval: Duration::ZERO,
            heartbeat_interval: Duration::ZERO,
            refresh: None,
        }
    }
}

struct Settings {
    sys: Arc<dyn Sys>,
    now: Clock,
    platform: Client,
    license: Arc<Resolver>,
    reader: Option<Arc<state::Reader>>,
    agent_version: String,
    arch: String,
    token_path: String,
    base_url_path: String,
    server_id_path: String,
    backups: Option<Arc<dyn Backups>>,
    keys_path: String,
    keys_owner: String,
    signers_path: String,
    keys_lock: String,
    euid: Euid,
    host_key_path: String,
    log_path: String,
    state_interval: Duration,
    heartbeat_interval: Duration,
    refresh: Option<Refresh>,
}

#[derive(Default)]
struct KeysState {
    pending: Vec<String>,
    pending_known: bool,
    silent_platform: bool,
    last_key_held: bool,
}

pub struct Daemon {
    options: Settings,
    journal: Arc<modules::Context>,
    last_report: Mutex<String>,
    keys: Mutex<KeysState>,
}

/// What one read of the platform left on the machine.
#[derive(Clone, Debug)]
pub struct Synced {
    pub license: License,
    pub keys: Vec<Key>,
    pub keys_changed: bool,
    pub pending: Vec<String>,
    pub target_version: String,
    pub synced_at: OffsetDateTime,
}

#[derive(Debug)]
pub enum Error {
    Store(StoreError),
    Platform(platform::Error),
    Sys(sys::Error),
    Keys(keys::Error),
    NotRoot,
    Text(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Store(error) => error.fmt(f),
            Error::Platform(error) => error.fmt(f),
            Error::Sys(error) => error.fmt(f),
            Error::Keys(error) => error.fmt(f),
            Error::NotRoot => f.write_str("the trust store is root's: pupitred serve does not run as root"),
            Error::Text(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Store(error) => Some(error),
            Error::Platform(error) => Some(error),
            _ => None,
        }
    }
}

impl From<StoreError> for Error {
    fn from(error: StoreError) -> Error {
        Error::Store(error)
    }
}

impl From<platform::Error> for Error {
    fn from(error: platform::Error) -> Error {
        Error::Platform(error)
    }
}

impl From<sys::Error> for Error {
    fn from(error: sys::Error) -> Error {
        Error::Sys(error)
    }
}

impl From<keys::Error> for Error {
    fn from(error: keys::Error) -> Error {
        Error::Keys(error)
    }
}

impl Error {
    /// errors.Is(err, platform.ErrNoToken), whether the store or a call found no token.
    pub fn no_token(&self) -> bool {
        match self {
            Error::Store(StoreError::NoToken) => true,
            Error::Platform(failure) => matches!(failure.cause.as_deref(), Some(platform::Cause::NoToken)),
            _ => false,
        }
    }

    pub fn platform(&self) -> Option<&platform::Error> {
        match self {
            Error::Platform(failure) => Some(failure),
            _ => None,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

fn or(value: String, default: &str) -> String {
    if value.is_empty() { default.to_string() } else { value }
}

impl Daemon {
    pub fn new(options: Options) -> Daemon {
        let now = options.now.unwrap_or_else(|| Arc::new(gocompat::time::now_local));
        let token_path = or(options.token_path, platform::DEFAULT_TOKEN_PATH);

        let license = options.license.unwrap_or_else(|| {
            Arc::new(Resolver::new(license::Options {
                sys: Some(options.sys.clone()),
                now: Some(now.clone()),
                token_path: token_path.clone(),
                ..license::Options::default()
            }))
        });

        let journal = modules::Context::new(ContextOptions {
            now: Some(now.clone()),
            log_path: options.log_path.clone(),
            ..ContextOptions::new(options.sys.clone(), pupitred())
        });

        Daemon {
            options: Settings {
                sys: options.sys,
                now,
                platform: options.platform,
                license,
                reader: options.reader,
                agent_version: options.agent_version,
                arch: or(options.arch, gocompat::goarch()),
                token_path,
                base_url_path: or(options.base_url_path, platform::DEFAULT_BASE_URL_PATH),
                server_id_path: or(options.server_id_path, platform::DEFAULT_SERVER_ID_PATH),
                backups: options.backups,
                keys_path: or(options.keys_path, DEFAULT_KEYS_PATH),
                keys_owner: or(options.keys_owner, DEFAULT_KEYS_OWNER),
                signers_path: or(options.signers_path, keys::DEFAULT_SIGNERS_PATH),
                keys_lock: options.keys_lock,
                // SAFETY: geteuid has no preconditions and cannot fail.
                euid: options.euid.unwrap_or_else(|| Arc::new(|| unsafe { libc::geteuid() })),
                host_key_path: or(options.host_key_path, DEFAULT_HOST_KEY_PATH),
                log_path: options.log_path,
                state_interval: if options.state_interval.is_zero() { DEFAULT_STATE_INTERVAL } else { options.state_interval },
                heartbeat_interval: if options.heartbeat_interval.is_zero() {
                    DEFAULT_HEARTBEAT_INTERVAL
                } else {
                    options.heartbeat_interval
                },
                refresh: options.refresh,
            },
            journal: Arc::new(journal),
            last_report: Mutex::new(String::new()),
            keys: Mutex::new(KeysState::default()),
        }
    }

    fn logf(&self, line: &str) {
        self.journal.log(line);
    }

    fn keys_state(&self) -> MutexGuard<'_, KeysState> {
        self.keys.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn sync(&self, ctx: &Channel) -> Result<Synced> {
        self.sync_at(ctx, "")
    }

    /// A key that starts or stops awaiting approval beats at once, so approving devices see it before the next heartbeat.
    pub fn sync_at(&self, ctx: &Channel, platform_url: &str) -> Result<Synced> {
        let (synced, moved) = self.read(ctx, platform_url)?;
        if !moved {
            return Ok(synced);
        }

        if let Err(error) = self.beat(ctx) {
            self.logf(&format!("heartbeat after the pending keys changed: {error}"));
        }

        Ok(synced)
    }

    fn read(&self, ctx: &Channel, platform_url: &str) -> Result<(Synced, bool)> {
        let client = self.client(platform_url)?;

        let answer = match client.state(ctx) {
            Ok(answer) => answer,
            Err(failure) => {
                if failure.revoked() && self.still_holds(&client.token) {
                    self.revoke();
                }

                return Err(failure.into());
            }
        };

        self.options.license.remember(&answer)?;

        self.keep_server_id(&client.token, &answer.server_id);

        let settled = self.settle(answer.keys.as_deref())?;

        let synced = Synced {
            license: self.options.license.current(),
            keys: settled.kept,
            keys_changed: settled.changed,
            pending: settled.pending,
            target_version: answer.target_version,
            synced_at: (self.options.now)(),
        };

        Ok((synced, settled.moved))
    }

    /// A read made with a token an enrolment just replaced names the server it left, so only the on-disk token counts.
    fn keep_server_id(&self, token: &str, id: &str) {
        let _state = self.keys_state();

        let _held = match self.lock_keys() {
            Ok(held) => held,
            Err(error) => {
                self.logf(&format!("server id not written: {error}"));

                return;
            }
        };

        if !self.still_holds(token) {
            return;
        }

        match platform::save_server_id(self.options.sys.as_ref(), &self.options.server_id_path, id) {
            Ok(true) => self.logf(&format!("server id {id} written to {}", self.options.server_id_path)),
            Ok(false) => {}
            Err(error) => self.logf(&format!("server id {} not written to {}: {error}", summary(id), self.options.server_id_path)),
        }
    }

    fn still_holds(&self, token: &str) -> bool {
        platform::load_token(self.options.sys.as_ref(), &self.options.token_path).is_ok_and(|current| current == token)
    }

    /// Keys survive a revocation: withdrawing them could remove the owner's last way in.
    fn revoke(&self) {
        self.logf("the platform no longer knows this server's token: revoked, license suspended, keys kept");

        if let Err(error) = self.options.license.suspend() {
            self.logf(&format!("license not suspended: {error}"));
        }
    }

    pub fn license(&self) -> License {
        self.options.license.current()
    }

    pub fn beat(&self, ctx: &Channel) -> Result<()> {
        let client = self.client("")?;

        Ok(client.beat(ctx, &self.sample())?)
    }

    /// Never carries a project name or a path: the platform only learns load and session kinds.
    fn sample(&self) -> Heartbeat {
        let mut beat = Heartbeat {
            stack_version: self.options.agent_version.clone(),
            agent_version: self.options.agent_version.clone(),
            ssh_user: self.options.keys_owner.clone(),
            backup: self.options.backups.as_ref().and_then(|backups| backups.beat()),
            keys: self.keys_beat(),
            ..Heartbeat::default()
        };

        let Some(reader) = &self.options.reader else {
            return beat;
        };

        let snapshot = reader.snapshot();
        let machine = &snapshot.machine;

        beat.disk = percent(machine.disk_total_gb - machine.disk_free_gb, machine.disk_total_gb);
        beat.ram = percent(machine.ram_used_mb as f64, machine.ram_total_mb as f64);
        beat.disk_total_gb = machine.disk_total_gb;
        beat.disk_free_gb = machine.disk_free_gb;
        beat.ram_total_mb = machine.ram_total_mb as f64;
        beat.ram_used_mb = machine.ram_used_mb as f64;
        beat.load = machine.load[0];
        beat.sessions = snapshot.sessions.iter().flatten().map(|session| session.kind.clone()).collect();
        beat.modules = snapshot.services.iter().flatten().map(|service| service.id.clone()).collect();

        beat
    }

    /// The enrolment token comes from stdin and never touches the disk.
    pub fn enroll(&self, ctx: &Channel, token: &str, platform_url: &str) -> Result<()> {
        let token = token.trim();
        if token.is_empty() {
            return Err(Error::Text("empty enrolment token".to_string()));
        }

        let journal = self.enrolment(token);
        let host_key = self.host_public_key()?;

        let enrollment = Enrollment {
            token: token.to_string(),
            host_public_key: host_key,
            agent_version: self.options.agent_version.clone(),
            arch: self.options.arch.clone(),
        };

        let server_token = self.platform(platform_url).exchange(ctx, &enrollment).map_err(|failure| masked(&journal, failure))?;

        self.adopt(platform_url, &server_token)?;

        journal.log(&format!("server enrolled, token written to {}", self.options.token_path));

        Ok(())
    }

    /// The URL is saved with the token so later reads never fall back to the hosted default; the old server id goes with the old token.
    fn adopt(&self, platform_url: &str, server_token: &str) -> Result<()> {
        let _state = self.keys_state();
        let _held = self.lock_keys()?;

        let machine = self.options.sys.as_ref();
        let saved_url = platform::save_base_url(machine, &self.options.base_url_path, platform_url);
        let saved_token = platform::save_token(machine, &self.options.token_path, server_token);

        match (saved_url, saved_token) {
            (Ok(()), Ok(())) => {}
            (Err(error), Ok(())) | (Ok(()), Err(error)) => return Err(error.into()),
            (Err(url), Err(token)) => return Err(Error::Text(format!("{url}\n{token}"))),
        }

        Ok(platform::forget_server_id(machine, &self.options.server_id_path)?)
    }

    fn enrolment(&self, token: &str) -> modules::Context {
        modules::Context::new(ContextOptions {
            now: Some(self.options.now.clone()),
            secrets: [("enrollment_token".to_string(), token.to_string())].into(),
            log_path: self.options.log_path.clone(),
            ..ContextOptions::new(self.options.sys.clone(), pupitred())
        })
    }

    fn host_public_key(&self) -> Result<String> {
        let raw = self
            .options
            .sys
            .read_file(&self.options.host_key_path)
            .map_err(|_| Error::Text(format!("unreadable host key: {}", self.options.host_key_path)))?;

        let line = String::from_utf8_lossy(&raw).trim().to_string();
        if let Err(error) = keys::parse_line(&line) {
            return Err(Error::Text(format!("unreadable host key: {error}")));
        }

        Ok(line)
    }

    pub fn keys(&self) -> Vec<Key> {
        keys::listed(self.journal.as_ref(), &self.options.keys_path)
    }

    pub fn synced_at(&self) -> OffsetDateTime {
        self.options.license.synced_at()
    }

    fn client(&self, platform_url: &str) -> Result<Client> {
        let mut client = platform::stored(
            self.options.sys.as_ref(),
            self.options.platform.clone(),
            &self.options.token_path,
            &self.options.base_url_path,
        )?;

        if !platform_url.is_empty() {
            client.base_url = platform_url.to_string();
        }

        Ok(client)
    }

    fn platform(&self, platform_url: &str) -> Client {
        if platform_url.is_empty() {
            return platform::located(self.options.sys.as_ref(), self.options.platform.clone(), &self.options.base_url_path);
        }

        Client { base_url: platform_url.to_string(), ..self.options.platform.clone() }
    }
}

fn pupitred() -> Manifest {
    Manifest { id: "pupitred".to_string(), ..Manifest::default() }
}

/// A platform echoing the enrolment token must not leak it into the refusal; a network cause stays verbatim.
fn masked(journal: &modules::Context, mut failure: platform::Error) -> Error {
    failure.message = journal.redact(&failure.message);

    Error::Platform(failure)
}

fn percent(used: f64, total: f64) -> f64 {
    if total <= 0.0 {
        return 0.0;
    }

    used / total * 100.0
}

fn summary(line: &str) -> String {
    if line.len() > 40 {
        return format!("{}…", gocompat::utf8::lossy(&line.as_bytes()[..40]));
    }

    line.to_string()
}
