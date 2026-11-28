use std::error::Error;
use std::sync::LazyLock;

use contract::{BACKUP, BACKUP_PROJECTS_ENV, BACKUP_PROJECTS_FULL, BACKUP_PROJECTS_NONE, ErrorCode};
use i18n::t;
use modules::Context;
use regex::Regex;
use s3::{Client, Kind};

use super::manifest::{DEFAULT_HOUR, DEFAULT_INTERVAL, DEFAULT_KEEP, DEFAULT_PREFIX, DEFAULT_REGION, LAST_HOUR, MAX_INTERVAL, MAX_KEEP};

static ENDPOINT: LazyLock<Regex> = LazyLock::new(|| compiled(&BACKUP.endpoint_pattern));
static BUCKET: LazyLock<Regex> = LazyLock::new(|| compiled(&BACKUP.bucket_pattern));
static REGION: LazyLock<Regex> = LazyLock::new(|| compiled(&BACKUP.region_pattern));

fn compiled(pattern: &str) -> Regex {
    gocompat::regex::compile(pattern).expect("the contract's backup patterns compile")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub path_style: bool,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub recipient: String,
    pub salt: String,
    pub interval_hours: i64,
    pub hour: i64,
    pub keep: i64,
    pub databases: bool,
    pub home: bool,
    pub projects: String,
    pub extra_paths: Vec<String>,
    /// Exclusions by name, so a project or database created later is backed up by default.
    pub exclude_projects: Vec<String>,
    pub exclude_databases: Vec<String>,
}

impl Settings {
    pub fn read(ctx: &Context) -> Settings {
        let mut settings = Settings {
            endpoint: trimmed(ctx, "endpoint"),
            region: trimmed(ctx, "region"),
            bucket: trimmed(ctx, "bucket"),
            prefix: trimmed(ctx, "prefix").trim_matches('/').to_string(),
            path_style: ctx.bool("path_style"),
            access_key_id: trimmed(ctx, "access_key_id"),
            secret_access_key: ctx.secret("secret_access_key"),
            recipient: trimmed(ctx, "recipient"),
            salt: trimmed(ctx, "kdf_salt"),
            interval_hours: within(ctx.int("interval_hours"), 0, MAX_INTERVAL, DEFAULT_INTERVAL),
            hour: within(ctx.int("hour"), 0, LAST_HOUR, DEFAULT_HOUR),
            keep: within(ctx.int("keep"), 1, MAX_KEEP, DEFAULT_KEEP),
            databases: ctx.bool("databases"),
            home: ctx.bool("home"),
            projects: projects_mode(ctx.bool("projects"), ctx.bool("projects_env_only")).into(),
            extra_paths: ctx.string_list("extra_paths"),
            exclude_projects: ctx.string_list("exclude_projects"),
            exclude_databases: ctx.string_list("exclude_databases"),
        };

        if settings.region.is_empty() {
            settings.region = DEFAULT_REGION.into();
        }

        if settings.prefix.is_empty() {
            settings.prefix = DEFAULT_PREFIX.into();
        }

        settings
    }

    pub fn leaves_out_project(&self, name: &str) -> bool {
        self.exclude_projects.iter().any(|excluded| excluded == name)
    }

    /// item is `engine:name`, or `redis:*` for the Redis snapshot.
    pub fn leaves_out_database(&self, item: &str) -> bool {
        self.exclude_databases.iter().any(|excluded| excluded == item)
    }

    pub fn configured(&self) -> bool {
        addressable(&self.endpoint, &self.bucket, &self.region)
            && !self.access_key_id.is_empty()
            && !self.secret_access_key.is_empty()
            && !self.recipient.is_empty()
            && !self.salt.is_empty()
    }

    pub fn client(&self) -> Client {
        Client {
            endpoint: self.endpoint.clone(),
            region: self.region.clone(),
            bucket: self.bucket.clone(),
            access_key_id: self.access_key_id.clone(),
            secret_access_key: self.secret_access_key.clone(),
            path_style: self.path_style,
            ..Client::default()
        }
    }

    pub fn server_prefix(&self, server_id: &str) -> String {
        format!("{}/{server_id}/", self.prefix)
    }
}

fn trimmed(ctx: &Context, key: &str) -> String {
    ctx.string(key).trim().to_string()
}

fn projects_mode(carried: bool, env_only: bool) -> &'static str {
    match (carried, env_only) {
        (false, _) => BACKUP_PROJECTS_NONE,
        (true, true) => BACKUP_PROJECTS_ENV,
        (true, false) => BACKUP_PROJECTS_FULL,
    }
}

fn within(value: i64, least: i64, most: i64, fallback: i64) -> i64 {
    if value < least || value > most { fallback } else { value }
}

/// Rechecked here so a hand-edited install.json cannot aim backups at a non-HTTPS endpoint.
pub fn addressable(endpoint: &str, bucket: &str, region: &str) -> bool {
    ENDPOINT.is_match(endpoint) && BUCKET.is_match(bucket) && REGION.is_match(region)
}

pub fn probe(client: &Client, prefix: &str) -> Result<(), Box<dyn Error + Send + Sync>> {
    client.head_bucket()?;

    let mut suffix = [0u8; 6];
    getrandom::fill(&mut suffix)?;

    let key = format!("{prefix}.probe-{}", suffix.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
    client.put(&key, b"pupitre", "text/plain")?;
    client.delete(&key)?;

    Ok(())
}

pub(super) fn probe_prefix(ctx: &Context, settings: &Settings) -> String {
    let id = platform::load_server_id(ctx.sys(), "");
    if id.is_empty() {
        return format!("{}/", settings.prefix);
    }

    settings.server_prefix(&id)
}

pub fn refusal(err: &(dyn Error + 'static)) -> (String, String) {
    let failure = err.downcast_ref::<s3::Error>();

    let detail = match failure {
        Some(failure) if !failure.message.is_empty() => format!("{} : {}", failure.code, failure.message),
        _ => err.to_string(),
    };

    match failure.map_or(Kind::Other, s3::Error::kind) {
        Kind::Unreachable => (t!("backup.storage.unreachable", detail), t!("backup.storage.unreachable.fix")),
        Kind::NoBucket => (t!("backup.storage.bucket"), t!("backup.storage.bucket.fix")),
        Kind::Denied => (t!("backup.storage.denied", detail), t!("backup.storage.denied.fix")),
        Kind::BadKey => (t!("backup.storage.key"), t!("backup.storage.key.fix")),
        Kind::BadSecret => (t!("backup.storage.secret"), t!("backup.storage.secret.fix")),
        Kind::Skewed => (t!("backup.storage.skewed"), t!("backup.storage.skewed.fix")),
        Kind::WrongRegion => (t!("backup.storage.region", region_of(failure)), t!("backup.storage.region.fix")),
        Kind::Other | Kind::NoKey => (t!("backup.storage.other", detail), t!("backup.storage.other.fix")),
    }
}

fn region_of(failure: Option<&s3::Error>) -> String {
    match failure {
        Some(failure) if !failure.region.is_empty() => failure.region.clone(),
        _ => "?".into(),
    }
}

pub fn storage_refused(err: &(dyn Error + 'static)) -> protocol::Error {
    let (message, fix) = refusal(err);

    protocol::Error::new(ErrorCode::StorageRefused, message).with_fix(fix)
}
