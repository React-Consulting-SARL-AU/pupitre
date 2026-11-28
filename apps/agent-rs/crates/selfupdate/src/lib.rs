use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use contract::{ErrorCode, Manifest};
use ed25519_compact::PublicKey;
use gocompat::context::Context as Channel;
use gocompat::json::nullable;
use gocompat::sprintf;
use i18n::t;
use modules::{Clock, ContextOptions};
use serde::{Deserialize, Serialize};
use sys::lock::Held;
use sys::{Command, Sys, systemd};

mod commands;
mod errors;
mod key;
mod verify;
mod version;

pub use commands::register_commands;
pub use key::{KeyError, embedded_public_key, parse_public_key};
pub use migrate::Error;
pub use verify::{decode_signature, fingerprint, signed_message, verify};
pub use version::{compare_versions, older};

use errors::*;

pub const DEFAULT_BINARY_PATH: &str = "/usr/local/bin/pupitred";
pub const DEFAULT_UNIT: &str = "pupitred";
pub const DEFAULT_LOCK_PATH: &str = "/var/lib/pupitre/upgrade.lock";

/// This binary's version, set by the release build as `PUPITRE_VERSION=<semver> cargo build`; a build without it is dev.
pub const VERSION: &str = match option_env!("PUPITRE_VERSION") {
    Some(version) => version,
    None => "dev",
};

const BINARY_MODE: u32 = 0o755;
const HEALTH_TIMEOUT: Duration = Duration::from_secs(30);

/// What a rollback puts back when the new binary migrated before failing.
pub trait Migrator: Send + Sync {
    fn ledger(&self) -> migrate::Ledger;
    fn backups(&self) -> Vec<migrate::Backup>;
    fn restore(&self, name: &str) -> Result<migrate::Outcome, migrate::Error>;
}

impl Migrator for migrate::Runner {
    fn ledger(&self) -> migrate::Ledger {
        migrate::Runner::ledger(self)
    }

    fn backups(&self) -> Vec<migrate::Backup> {
        migrate::Runner::backups(self)
    }

    fn restore(&self, name: &str) -> Result<migrate::Outcome, migrate::Error> {
        migrate::Runner::restore(self, name)
    }
}

#[derive(Clone)]
pub struct Options {
    pub sys: Arc<dyn Sys>,
    pub now: Option<Clock>,
    pub version: String,
    /// Empty is this build's own, named as Go's GOARCH names it.
    pub arch: String,
    pub binary_path: String,
    pub token_path: String,
    pub unit: String,
    pub log_path: String,
    pub platform: platform::Client,
    /// The platform the enrolment wrote, read as the daemon reads it; empty is `/etc/pupitre/platform.url`.
    pub base_url_path: String,
    /// Empty takes the key embedded at build time.
    pub public_key: Vec<u8>,
    pub migrator: Option<Arc<dyn Migrator>>,
    /// Held by upgrades against one another; empty takes no lock.
    pub upgrade_lock: String,
    /// Held by installs, backups and restores, which a restart would cut short; empty takes no lock.
    pub install_lock: String,
}

impl Options {
    pub fn new(sys: Arc<dyn Sys>) -> Options {
        Options {
            sys,
            now: None,
            version: String::new(),
            arch: String::new(),
            binary_path: String::new(),
            token_path: String::new(),
            unit: String::new(),
            log_path: String::new(),
            platform: platform::Client::default(),
            base_url_path: String::new(),
            public_key: Vec::new(),
            migrator: None,
            upgrade_lock: String::new(),
            install_lock: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub version: String,
    pub signature: String,
    pub allow_downgrade: bool,
}

/// A binary the app pushed, for `pupitred binary install`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Staged {
    pub version: String,
    pub signature: String,
    pub binary: Vec<u8>,
    pub allow_downgrade: bool,
    /// Sudo asked for the password; the bare `pupitred binary install` line runs without one.
    pub privileged: bool,
}

/// The answer to agent.upgrade.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Upgraded {
    pub previous_version: String,
    pub version: String,
    pub restarting: bool,
}

/// What `pupitred version --json` prints, which a predecessor reads to greet this binary in its own protocol.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Identity {
    #[serde(deserialize_with = "nullable")]
    pub version: String,
    #[serde(deserialize_with = "nullable")]
    pub protocol: i64,
}

impl Identity {
    pub fn current() -> Identity {
        Identity { version: VERSION.to_string(), protocol: contract::protocol_version() }
    }
}

struct Published {
    fingerprint: String,
    signature: Vec<u8>,
}

struct ConfigBefore {
    revision: i64,
    batches: BTreeSet<String>,
}

#[derive(Serialize)]
struct HelloRequest {
    cmd: &'static str,
    id: i64,
    params: HelloParams,
}

#[derive(Serialize)]
struct HelloParams {
    app_version: String,
    protocol: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct HelloAnswer {
    #[serde(deserialize_with = "nullable")]
    ok: bool,
    #[serde(deserialize_with = "nullable")]
    result: HelloResult,
    error: Option<HelloError>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct HelloResult {
    #[serde(deserialize_with = "nullable")]
    agent_version: String,
}

/// The code stays a string: a newer binary may refuse with one this build does not know.
#[derive(Default, Deserialize)]
#[serde(default)]
struct HelloError {
    #[serde(deserialize_with = "nullable")]
    code: String,
    #[serde(deserialize_with = "nullable")]
    message: String,
}

pub struct Upgrader {
    options: Options,
}

fn hold(path: &str, busy: fn() -> protocol::Error) -> Result<Held, Error> {
    sys::lock::acquire(path)?.ok_or_else(|| busy().into())
}

/// Go's GOARCH for the architecture this binary runs on: the name the release signature binds.
fn go_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    }
}

impl Upgrader {
    pub fn new(options: Options) -> Upgrader {
        Upgrader { options }
    }

    pub fn upgrade(&self, request: &Request) -> Result<Upgraded, Error> {
        let ctx = self.context();

        let key = self.public_key().map_err(|error| unverifiable(&error))?;

        let token = platform::load_token(self.options.sys.as_ref(), &self.options.token_path)
            .map_err(|error| protocol::Error::new(ErrorCode::BadRequest, error.to_string()).with_fix(t!("selfupdate.token.missing.fix")))?;

        let _unlock = hold(&self.options.upgrade_lock, upgrade_busy)?;

        // Go reads only PUPITRE_PLATFORM_URL here, so a server enrolled elsewhere upgraded against the default origin.
        let located = platform::located(self.options.sys.as_ref(), self.options.platform.clone(), &self.options.base_url_path);
        let client = platform::Client { token, ..located };
        let background = Channel::background();

        let state = client.state(&background);

        let version = self.resolve(&request.version, &state)?;
        self.hold_the_floor(&ctx, request.allow_downgrade, &version, state.as_ref().ok())?;

        let release = self.published(&ctx, &client, &version, &request.signature)?;

        let binary = client.release(&background, &version).map_err(|error| download_failed(&version, &error))?;

        let computed = fingerprint(&binary);
        ctx.log(&sprintf!("version %s downloaded, %d bytes, fingerprint %s", &version, binary.len(), &computed));

        if !release.fingerprint.is_empty() && release.fingerprint != computed {
            return Err(corrupted(&version, &release.fingerprint, &computed).into());
        }

        if !verify(&key, &version, self.arch(), &computed, &release.signature) {
            return Err(bad_signature(&version).into());
        }

        self.install(&ctx, &version, &binary)
    }

    /// Held to the same bar as a download: embedded-key signature over version, arch and bytes, running version as floor.
    pub fn place(&self, staged: &Staged) -> Result<Upgraded, Error> {
        let ctx = self.context();
        let computed = fingerprint(&staged.binary);

        match self.public_key() {
            Err(KeyError::Absent) if !staged.privileged => return Err(unsigned_refused().into()),
            Err(KeyError::Absent) => {
                ctx.log(&sprintf!("no release key in this build: version %s placed without a signature check", &staged.version));
            }
            Err(error) => return Err(unverifiable(&error).into()),
            Ok(key) => {
                let signature = decode_signature(&staged.signature).map_err(|error| unverifiable(&error))?;

                if !verify(&key, &staged.version, self.arch(), &computed, &signature) {
                    return Err(bad_signature(&staged.version).into());
                }
            }
        }

        let _unlock = hold(&self.options.upgrade_lock, upgrade_busy)?;

        // A pushed binary is not asked of the platform, so only the running version holds the floor.
        self.hold_the_floor(&ctx, staged.allow_downgrade, &staged.version, None)?;

        ctx.log(&sprintf!("version %s pushed, %d bytes, fingerprint %s", &staged.version, staged.binary.len(), &computed));

        self.install(&ctx, &staged.version, &staged.binary)
    }

    /// The platform's word beats the caller's; the parameter is the way back when the platform is out of reach.
    fn published(&self, ctx: &modules::Context, client: &platform::Client, version: &str, offered: &str) -> Result<Published, Error> {
        let failure = match client.release_metadata(&Channel::background(), version) {
            Ok(info) => {
                let signature = decode_signature(&info.signature).map_err(|error| unverifiable(&error))?;

                return Ok(Published { fingerprint: info.sha256, signature });
            }
            Err(failure) => failure,
        };

        if offered.is_empty() {
            return Err(metadata_failed(version, &failure).into());
        }

        ctx.log(&sprintf!(
            "fingerprint of version %s unreadable (%s), falling back to the signature from the parameters",
            version,
            failure.to_string()
        ));

        let signature = decode_signature(offered).map_err(|error| unverifiable(&error))?;

        Ok(Published { fingerprint: String::new(), signature })
    }

    /// A signature never expires, so only this floor stops an old faulty version from coming back.
    fn hold_the_floor(
        &self,
        ctx: &modules::Context,
        allow_downgrade: bool,
        version: &str,
        state: Option<&platform::State>,
    ) -> Result<(), Error> {
        let floor = self.floor(state);

        if floor.is_empty() || !older(version, &floor) {
            return Ok(());
        }

        if allow_downgrade {
            ctx.log(&sprintf!("floor %s lifted at the owner's request to install %s", &floor, version));

            return Ok(());
        }

        Err(refused_downgrade(version, &floor).into())
    }

    /// The running version holds offline; the platform can only raise it, and a dev build is no floor.
    fn floor(&self, state: Option<&platform::State>) -> String {
        let running = if version::is_semver(&self.options.version) { self.options.version.clone() } else { String::new() };

        match state {
            Some(state) if !state.minimum_version.is_empty() && (running.is_empty() || older(&running, &state.minimum_version)) => {
                state.minimum_version.clone()
            }
            _ => running,
        }
    }

    /// Nothing touched the disk before this point: an unverified binary is never written.
    fn install(&self, ctx: &modules::Context, version: &str, binary: &[u8]) -> Result<Upgraded, Error> {
        let path = self.binary_path();

        let previous = ctx.sys().read_file(path).map_err(|error| {
            protocol::Error::new(ErrorCode::Internal, t!("selfupdate.binary.unreadable", path, error.to_string()))
                .with_fix(t!("selfupdate.root.required.fix"))
        })?;

        if previous == binary {
            ctx.log(&sprintf!("version %s already in place, nothing to replace", version));

            return Ok(Upgraded { previous_version: self.options.version.clone(), version: version.to_string(), restarting: false });
        }

        // A restart kills whatever the daemon runs; released once the new unit is up so the new binary can migrate.
        let release = hold(&self.options.install_lock, install_busy)?;

        let before = self.config_before();

        if let Err(error) = ctx.sys().write_file(path, binary, BINARY_MODE) {
            return Err(protocol::Error::new(ErrorCode::Internal, t!("selfupdate.replace.failed", path, error.to_string()))
                .with_fix(t!("selfupdate.replace.failed.fix"))
                .into());
        }

        let restarted = self.restart(ctx);
        drop(release);

        let restarting = match restarted {
            Ok(restarting) => restarting,
            Err(error) => return self.rollback(ctx, &previous, &before, restart_failed(version, &error)),
        };

        let running = match self.hello(ctx, version) {
            Ok(running) => running,
            Err(reason) => return self.rollback(ctx, &previous, &before, silent(version, &self.options.version, &reason)),
        };

        ctx.log(&sprintf!("agent %s installed, unit %s restarted", &running, self.unit()));

        Ok(Upgraded { previous_version: self.options.version.clone(), version: running, restarting })
    }

    /// The previous binary never left memory, so nothing the failed upgrade spoiled on disk is needed.
    fn rollback(&self, ctx: &modules::Context, previous: &[u8], before: &ConfigBefore, cause: protocol::Error) -> Result<Upgraded, Error> {
        if let Err(error) = ctx.sys().write_file(self.binary_path(), previous, BINARY_MODE) {
            return Err(protocol::Error::new(ErrorCode::Internal, t!("selfupdate.rollback.failed", cause.to_string(), error.to_string()))
                .with_fix(t!("selfupdate.rollback.failed.fix"))
                .into());
        }

        // Before the restart: the previous binary refuses a configuration ahead of its revision.
        let unrestored = self.restore_config(ctx, before);

        if let Err(error) = self.restart(ctx) {
            ctx.log(&sprintf!("unit %s not restarted after the rollback: %s", self.unit(), error.to_string()));
        }

        ctx.log(&sprintf!("rolled back to agent %s", &self.options.version));

        if let Some(unrestored) = unrestored {
            return Err(protocol::Error::new(ErrorCode::Internal, t!("selfupdate.config.unrestored", cause.to_string(), unrestored))
                .with_fix(t!("selfupdate.config.unrestored.fix"))
                .into());
        }

        Err(cause.into())
    }

    fn config_before(&self) -> ConfigBefore {
        let Some(migrator) = &self.options.migrator else {
            return ConfigBefore { revision: 0, batches: BTreeSet::new() };
        };

        ConfigBefore { revision: migrator.ledger().revision, batches: migrator.backups().into_iter().map(|batch| batch.name).collect() }
    }

    /// Only the batch the new binary took since the upgrade began, from the revision this binary reads.
    fn restore_config(&self, ctx: &modules::Context, before: &ConfigBefore) -> Option<String> {
        let migrator = self.options.migrator.as_ref()?;

        if migrator.ledger().revision == before.revision {
            return None;
        }

        let Some(batch) =
            migrator.backups().into_iter().find(|batch| !before.batches.contains(&batch.name) && batch.from == before.revision)
        else {
            return Some(t!("selfupdate.config.batch.missing", before.revision));
        };

        if let Err(error) = migrator.restore(&batch.name) {
            return Some(error.to_string());
        }

        ctx.log(&sprintf!("configuration put back to revision %d from %s", before.revision, &batch.name));

        None
    }

    fn restart(&self, ctx: &modules::Context) -> sys::Result<bool> {
        if !systemd::loaded(ctx, self.unit()) {
            ctx.log(&sprintf!("unit %s absent, no restart", self.unit()));

            return Ok(false);
        }

        systemd::restart(ctx, self.unit())?;

        Ok(true)
    }

    /// A binary too old to say is asked in this binary's protocol.
    fn spoken(&self, ctx: &modules::Context) -> i64 {
        let asked = Command { timeout: Some(HEALTH_TIMEOUT), ..Command::new(&[self.binary_path(), "version", "--json"]) };

        let Ok(out) = sys::exec(ctx, asked) else {
            return contract::protocol_version();
        };

        match gocompat::json::unmarshal::<Identity>(first_line(&out.stdout).as_bytes()) {
            Ok(identity) if identity.protocol > 0 => identity.protocol,
            _ => contract::protocol_version(),
        }
    }

    /// Asked in its own protocol and as its own version: a new generation or a raised app floor is for the app to follow, not a binary to roll back.
    fn hello(&self, ctx: &modules::Context, version: &str) -> Result<String, String> {
        let request =
            HelloRequest { cmd: "hello", id: 1, params: HelloParams { app_version: version.to_string(), protocol: self.spoken(ctx) } };

        let mut stdin = gocompat::json::marshal(&request);
        stdin.push(b'\n');

        let asked = Command { stdin, timeout: Some(HEALTH_TIMEOUT), ..Command::new(&[self.binary_path(), "serve"]) };
        let out = sys::exec(ctx, asked).map_err(|error| error.to_string())?;

        let answer: HelloAnswer =
            gocompat::json::unmarshal(first_line(&out.stdout).as_bytes()).map_err(|_| "unreadable answer to hello".to_string())?;

        if !answer.ok {
            return Err(reason(answer.error));
        }

        if answer.result.agent_version.is_empty() {
            return Err("hello without an agent version".to_string());
        }

        Ok(answer.result.agent_version)
    }

    fn resolve(&self, wanted: &str, state: &Result<platform::State, platform::Error>) -> Result<String, Error> {
        if !wanted.is_empty() {
            return Ok(wanted.to_string());
        }

        let state = state.as_ref().map_err(state_failed)?;

        if state.target_version.is_empty() {
            return Err(protocol::Error::new(ErrorCode::BadRequest, t!("selfupdate.target.none"))
                .with_fix(t!("selfupdate.state.unreadable.fix"))
                .into());
        }

        Ok(state.target_version.clone())
    }

    fn public_key(&self) -> Result<PublicKey, KeyError> {
        match PublicKey::from_slice(&self.options.public_key) {
            Ok(key) => Ok(key),
            Err(_) => embedded_public_key(),
        }
    }

    fn context(&self) -> modules::Context {
        let manifest = Manifest { id: "pupitred".to_string(), ..Manifest::default() };

        modules::Context::new(ContextOptions {
            now: self.options.now.clone(),
            log_path: self.options.log_path.clone(),
            ..ContextOptions::new(self.options.sys.clone(), manifest)
        })
    }

    fn arch(&self) -> &str {
        if self.options.arch.is_empty() { go_arch() } else { &self.options.arch }
    }

    fn binary_path(&self) -> &str {
        if self.options.binary_path.is_empty() { DEFAULT_BINARY_PATH } else { &self.options.binary_path }
    }

    fn unit(&self) -> &str {
        if self.options.unit.is_empty() { DEFAULT_UNIT } else { &self.options.unit }
    }
}

fn first_line(output: &str) -> &str {
    output.split('\n').map(str::trim).find(|line| !line.is_empty()).unwrap_or_default()
}

fn reason(failure: Option<HelloError>) -> String {
    match failure {
        Some(failure) => format!("{} : {}", failure.code, failure.message),
        None => "hello refused without a reason".to_string(),
    }
}
