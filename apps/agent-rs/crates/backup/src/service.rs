use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32};
use std::time::Duration;

use contract::{BACKUP_PART_DATABASE, BACKUP_PART_PATH, BACKUP_PART_PROJECT, BackupPart, ErrorCode};
use i18n::t;
use modules::{Clock, Context, Engine, StepError};
use sys::file;
use time::{OffsetDateTime, UtcOffset};

use crate::record::{DEFAULT_MARKER_PATH, DEFAULT_STAGING_PATH, DEFAULT_STATE_PATH, Marker, Record};

pub const DEFAULT_HOME: &str = "/home/dev";
pub const DEFAULT_OWNER: &str = "dev";

pub(crate) const PART_SUFFIX: &str = ".pupitre";

/// A failed part replays the whole backup, which only copies what did not change.
pub(crate) const REPLAY_RUN: &str = "sudo pupitred dev backup now";

pub(crate) const PLATFORM_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetupFile {
    pub name: String,
    pub path: String,
}

/// What the setup part carries, under the names a restore lays them back by.
pub fn setup(install: &str, local: &str, conf: &str, ledger: &str, env: &str, running: &str) -> Vec<SetupFile> {
    [
        ("etc/pupitre/install.json", install),
        ("etc/pupitre/projects.local.json", local),
        ("etc/pupitre/projects.conf", conf),
        ("etc/pupitre/migrations.json", ledger),
        ("etc/pupitre/env", env),
        ("var/lib/pupitre/projects.running.json", running),
    ]
    .into_iter()
    .map(|(name, path)| SetupFile { name: name.into(), path: path.into() })
    .collect()
}

#[derive(Clone, Debug, Default)]
pub struct Paths {
    pub state: String,
    pub marker: String,
    pub staging: String,
    pub server_id: String,
    pub home: String,
    pub setup: Vec<SetupFile>,
}

impl Paths {
    fn resolved(mut self) -> Paths {
        let or = |value: &mut String, fallback: &str| {
            if value.is_empty() {
                *value = fallback.to_string();
            }
        };

        or(&mut self.state, DEFAULT_STATE_PATH);
        or(&mut self.marker, DEFAULT_MARKER_PATH);
        or(&mut self.staging, DEFAULT_STAGING_PATH);
        or(&mut self.server_id, platform::DEFAULT_SERVER_ID_PATH);
        or(&mut self.home, DEFAULT_HOME);

        self
    }
}

/// The offset a zone keeps at an instant: Go's *time.Location, as far as the schedule needs one.
pub type Zone = Arc<dyn Fn(OffsetDateTime) -> UtcOffset + Send + Sync>;
pub type PlatformSource = Arc<dyn Fn() -> Result<platform::Client, platform::StoreError> + Send + Sync>;
pub type MigrateOptions = Arc<dyn Fn() -> migrate::Options + Send + Sync>;
/// How tests point a client at their fake bucket.
pub type Reach = Arc<dyn Fn(s3::Client) -> s3::Client + Send + Sync>;

pub struct Options {
    pub engine: Arc<Engine>,
    pub reader: Arc<state::Reader>,
    pub migrate: MigrateOptions,
    pub platform: PlatformSource,
    pub agent_version: String,
    pub paths: Paths,
    pub owner: String,
    pub now: Option<Clock>,
    /// None is the machine's own zone, as Go's time.Local.
    pub zone: Option<Zone>,
    pub reach: Option<Reach>,
}

/// Shared by every channel and the daemon: one count of backups under way, one scheduled turn at a time.
#[derive(Clone)]
pub struct Service(pub(crate) Arc<Inner>);

pub(crate) struct Inner {
    pub(crate) options: Options,
    pub(crate) paths: Paths,
    /// Scheduled backups run apart from the daemon's loop, one at a time.
    pub(crate) turning: AtomicBool,
    /// Status trusts this process's count before any record another process may have left.
    pub(crate) running: AtomicI32,
}

impl Service {
    pub fn new(mut options: Options) -> Service {
        if options.owner.is_empty() {
            options.owner = DEFAULT_OWNER.to_string();
        }

        let paths = options.paths.clone().resolved();

        Service(Arc::new(Inner { options, paths, turning: AtomicBool::new(false), running: AtomicI32::new(0) }))
    }

    pub(crate) fn options(&self) -> &Options {
        &self.0.options
    }

    pub(crate) fn paths(&self) -> &Paths {
        &self.0.paths
    }

    pub(crate) fn now(&self) -> OffsetDateTime {
        self.options().now.as_ref().map_or_else(OffsetDateTime::now_utc, |now| now())
    }

    pub(crate) fn offset_at(&self, at: OffsetDateTime) -> UtcOffset {
        match &self.options().zone {
            Some(zone) => zone(at),
            None => gocompat::time::local(at).offset(),
        }
    }

    pub(crate) fn bucket(&self, client: s3::Client) -> s3::Client {
        match &self.options().reach {
            Some(reach) => reach(client),
            None => client,
        }
    }

    pub fn server_id(&self) -> String {
        platform::load_server_id(self.options().engine.sys.as_ref(), &self.paths().server_id)
    }

    pub(crate) fn install_path(&self) -> &str {
        self.options().engine.install_path()
    }

    /// An unreadable record is an empty one: it only ever says what happened, never what may be done.
    pub(crate) fn record(&self, ctx: &Context) -> Record {
        let Ok(raw) = ctx.sys().read_file(&self.paths().state) else {
            return Record::default();
        };

        match Record::read(&raw) {
            Ok(record) => record,
            Err(error) => {
                ctx.log(&format!("{} unreadable, taken as empty: {error}", self.paths().state));

                Record::default()
            }
        }
    }

    pub(crate) fn keep(&self, ctx: &Context, record: &Record) -> modules::Result<()> {
        write_json(ctx, &self.paths().state, &record.encode())
    }

    pub(crate) fn marker(&self, ctx: &Context) -> Option<Marker> {
        let raw = ctx.sys().read_file(&self.paths().marker).ok()?;

        Marker::read(&raw).ok()
    }

    pub(crate) fn platform(&self) -> Result<platform::Client, platform::StoreError> {
        let client = (self.options().platform)()?;

        Ok(platform::Client { control_timeout: PLATFORM_TIMEOUT, ..client })
    }
}

pub(crate) fn write_json(ctx: &Context, path: &str, encoded: &[u8]) -> modules::Result<()> {
    ctx.sys().mkdir_all(&sys::path::dir(path), 0o755)?;

    Ok(file::write_atomic(ctx, path, encoded, 0o600)?)
}

/// What a step or a warning says of a failure: a refusal's own words, the storage's reading, or the error's text.
pub(crate) fn describe(error: &(dyn Error + 'static)) -> String {
    if let Some(refusal) = error.downcast_ref::<protocol::Error>() {
        return refusal.message.clone();
    }

    if let Some(step) = error.downcast_ref::<StepError>() {
        return step.message.clone();
    }

    if error.downcast_ref::<s3::Error>().is_some() {
        return core_modules::backup::refusal(error).0;
    }

    error.to_string()
}

/// A bucket's refusal reaches the app as the storage's; any other failure as it is.
pub(crate) fn refused(error: modules::Error) -> modules::Error {
    if error.downcast_ref::<s3::Error>().is_some() {
        return core_modules::backup::storage_refused(error.as_ref()).into();
    }

    error
}

pub(crate) fn unconfigured() -> protocol::Error {
    protocol::Error::new(ErrorCode::ModuleNotFound, t!("backup.unconfigured")).with_fix(t!("backup.unconfigured.fix"))
}

pub(crate) fn unnamed() -> protocol::Error {
    protocol::Error::bad_request(t!("backup.server_id.unknown")).with_fix(t!("backup.server_id.unknown.fix"))
}

/// Also what the next backup recognises the part by.
pub(crate) fn step_of(part: &BackupPart) -> String {
    match part.kind.as_str() {
        BACKUP_PART_DATABASE => db_step(&part.engine, &part.name),
        BACKUP_PART_PROJECT => format!("{BACKUP_PART_PROJECT}:{}", part.name),
        BACKUP_PART_PATH => format!("{BACKUP_PART_PATH}:{}", part.path),
        _ => part.kind.clone(),
    }
}

pub(crate) fn db_step(engine: &str, name: &str) -> String {
    format!("db:{engine}:{name}")
}

pub(crate) fn without(ids: &[String], gone: &[String]) -> Vec<String> {
    ids.iter().filter(|id| !gone.contains(id)).cloned().collect()
}
