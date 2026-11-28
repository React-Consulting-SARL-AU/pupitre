use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use contract::{ConfigRevision, ConfigState};
use gocompat::json::is_zero;
use gocompat::sprintf;
use serde::Serialize;
use sys::Sys;
use time::OffsetDateTime;

mod backup;
mod cli;
mod commands;
mod context;
mod errors;
mod json;
mod key_signers;
mod ledger;
mod migrations;
mod paths;

pub use backup::{BackedUp, Backup};
pub use cli::run_command;
pub use commands::register_commands;
pub use context::{Clock, Context, Logf, Refusal};
pub use errors::Error;
pub use ledger::{Applied, Ledger};
pub use migrations::all;
pub use paths::{DEFAULT_BACKUPS, DEFAULT_DIR, DEFAULT_KEEP, DEFAULT_LEDGER, MODE, Paths, Target};

use ledger::{read_ledger, write_ledger};

pub const COMMAND: &str = "migrate";

pub type Apply = Arc<dyn Fn(&Context) -> Result<(), Refusal> + Send + Sync>;

/// The id is never reused nor reordered; touches is what gets backed up and restored; since is informational only.
#[derive(Clone)]
pub struct Migration {
    pub id: i64,
    pub slug: String,
    pub since: String,
    pub touches: Vec<Target>,
    pub apply: Apply,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Run {
    pub id: i64,
    pub slug: String,
    pub ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub id: i64,
    pub slug: String,
    pub message: String,
}

/// The answer to agent.migrate.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub revision: i64,
    pub expected: i64,
    pub state: ConfigState,
    pub applied: Vec<Run>,
    pub pending: Vec<i64>,
    #[serde(skip_serializing_if = "is_zero")]
    pub backup: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    pub restored: bool,
}

pub struct Options {
    pub sys: Arc<dyn Sys>,
    pub now: Option<Clock>,
    pub agent_version: String,
    pub paths: Paths,
    /// None runs the registry, all().
    pub migrations: Option<Vec<Migration>>,
    pub keep: usize,
    pub logf: Option<Logf>,
}

impl Options {
    pub fn new(sys: Arc<dyn Sys>) -> Options {
        Options { sys, now: None, agent_version: String::new(), paths: Paths::default(), migrations: None, keep: 0, logf: None }
    }
}

pub struct Runner {
    options: Options,
    paths: Paths,
    migrations: Vec<Migration>,
    /// A refusal restores the files, so the ledger alone would read as merely pending until a run goes through.
    refused: AtomicBool,
}

impl Runner {
    pub fn new(mut options: Options) -> Runner {
        let mut migrations = options.migrations.take().unwrap_or_else(all);
        migrations.sort_by_key(|migration| migration.id);

        let paths = options.paths.resolved();

        Runner { options, paths, migrations, refused: AtomicBool::new(false) }
    }

    pub fn expected(&self) -> i64 {
        self.migrations.last().map_or(0, |migration| migration.id)
    }

    /// No lock and no write: every session asks it, including one opened while an install runs.
    pub fn state(&self) -> ConfigRevision {
        let expected = self.expected();

        let Ok(ledger) = read_ledger(self.sys(), &self.paths.ledger) else {
            return ConfigRevision { revision: 0, expected, state: ConfigState::Failed };
        };

        let mut state = state_of(ledger.revision, expected);
        if state == ConfigState::Pending && self.refused.load(Ordering::SeqCst) {
            state = ConfigState::Failed;
        }

        ConfigRevision { revision: ledger.revision, expected, state }
    }

    /// A refusing migration is reported in the outcome, not as an error, so the backup and the failure are not lost.
    pub fn run(&self) -> Result<Outcome, Error> {
        let mut ledger = read_ledger(self.sys(), &self.paths.ledger)?;
        let expected = self.expected();

        if ledger.revision >= expected {
            self.refused.store(false, Ordering::SeqCst);

            return Ok(settled(ledger.revision, expected, Vec::new()));
        }

        let pending = self.after(ledger.revision);

        // An unconfigured machine has no old shape to carry over, so it is stamped at the current revision.
        if !self.configured() {
            ledger.revision = expected;
            ledger.agent_version = self.options.agent_version.clone();

            write_ledger(&self.context(), &self.paths.ledger, &ledger)?;
            self.refused.store(false, Ordering::SeqCst);

            return Ok(settled(expected, expected, Vec::new()));
        }

        // A running install migrated before it started; report pending rather than wait minutes on its lock.
        let Some(held) = sys::lock::acquire(&self.paths.lock)? else {
            return Ok(settled(ledger.revision, expected, ids(&pending)));
        };

        let outcome = self.apply(ledger, &pending, expected);
        held.release();

        outcome
    }

    fn apply(&self, mut ledger: Ledger, pending: &[Migration], expected: i64) -> Result<Outcome, Error> {
        let ctx = self.context();
        let from = ledger.revision;

        let backup = self.snapshot(&ctx, from, expected, &self.backed_up(pending))?;
        let mut applied = Vec::new();

        for migration in pending {
            let started = self.now();
            let monotonic = Instant::now();
            ctx.log(&sprintf!("migration %d %s", migration.id, &migration.slug));

            if let Err(cause) = guarded(migration, &ctx) {
                return Ok(self.rollback(&ctx, backup, migration, &cause, from, expected));
            }

            let ms = self.elapsed_ms(started, monotonic);
            applied.push(Run { id: migration.id, slug: migration.slug.clone(), ms });

            ledger.revision = migration.id;
            ledger.agent_version = self.options.agent_version.clone();
            ledger.applied.push(Applied {
                agent_version: self.options.agent_version.clone(),
                at: gocompat::time::rfc3339(started),
                id: migration.id,
                ms,
                slug: migration.slug.clone(),
            });

            // Written per migration so a power loss mid-batch replays only what is still owed.
            write_ledger(&ctx, &self.paths.ledger, &ledger)?;
        }

        self.prune();
        self.refused.store(false, Ordering::SeqCst);

        let mut outcome = settled(ledger.revision, expected, Vec::new());
        outcome.applied = applied;
        outcome.backup = backup;

        Ok(outcome)
    }

    /// The whole batch goes back, ledger included: half a batch is a shape no binary was written to read.
    fn rollback(&self, ctx: &Context, backup: String, migration: &Migration, cause: &str, from: i64, expected: i64) -> Outcome {
        let restored = self.restore_files(ctx, &backup).is_ok();
        self.refused.store(true, Ordering::SeqCst);
        ctx.log(&sprintf!("migration %d %s refused: %s", migration.id, &migration.slug, cause));

        let mut outcome = settled(from, expected, ids(&self.after(from)));
        outcome.state = ConfigState::Failed;
        outcome.backup = backup;
        outcome.restored = restored;
        outcome.failure = Some(Failure { id: migration.id, slug: migration.slug.clone(), message: cause.to_string() });

        outcome
    }

    /// The ledger goes back with the files so the next start replays the batch; whatever was configured since is lost.
    pub fn restore(&self, name: &str) -> Result<Outcome, Error> {
        let Some(held) = sys::lock::acquire(&self.paths.lock)? else {
            return Err(errors::busy());
        };

        let ctx = self.context();
        self.restore_files(&ctx, name)?;
        self.refused.store(false, Ordering::SeqCst);

        let ledger = read_ledger(self.sys(), &self.paths.ledger)?;
        held.release();

        Ok(settled(ledger.revision, self.expected(), ids(&self.after(ledger.revision))))
    }

    /// For display only: an unreadable ledger shows as empty, and state says why.
    pub fn ledger(&self) -> Ledger {
        read_ledger(self.sys(), &self.paths.ledger).unwrap_or_default()
    }

    pub fn pending(&self) -> Vec<Migration> {
        self.after(self.ledger().revision)
    }

    fn after(&self, revision: i64) -> Vec<Migration> {
        self.migrations.iter().filter(|migration| migration.id > revision).cloned().collect()
    }

    fn configured(&self) -> bool {
        matches!(self.sys().exists(&self.paths.install), Ok(true))
    }

    fn context(&self) -> Context {
        let now = self.options.now.clone().unwrap_or_else(|| Arc::new(OffsetDateTime::now_utc));

        Context::new(self.paths.clone(), self.options.sys.clone(), self.options.logf.clone(), now)
    }

    fn sys(&self) -> &dyn Sys {
        self.options.sys.as_ref()
    }

    fn now(&self) -> OffsetDateTime {
        match &self.options.now {
            Some(now) => now(),
            None => OffsetDateTime::now_utc(),
        }
    }

    /// Go's time.Now carries a monotonic reading; only an injected clock is read twice.
    fn elapsed_ms(&self, wall: OffsetDateTime, monotonic: Instant) -> i64 {
        match &self.options.now {
            Some(now) => (now() - wall).whole_milliseconds() as i64,
            None => monotonic.elapsed().as_millis() as i64,
        }
    }
}

fn state_of(revision: i64, expected: i64) -> ConfigState {
    match revision.cmp(&expected) {
        std::cmp::Ordering::Equal => ConfigState::Current,
        std::cmp::Ordering::Greater => ConfigState::Ahead,
        std::cmp::Ordering::Less => ConfigState::Pending,
    }
}

fn settled(revision: i64, expected: i64, pending: Vec<i64>) -> Outcome {
    Outcome { revision, expected, state: state_of(revision, expected), pending, ..Outcome::default() }
}

fn ids(migrations: &[Migration]) -> Vec<i64> {
    migrations.iter().map(|migration| migration.id).collect()
}

/// A panic refuses like an error; otherwise serve would crash at every reconnection with the lock held.
fn guarded(migration: &Migration, ctx: &Context) -> Result<(), String> {
    match catch_unwind(AssertUnwindSafe(|| (migration.apply)(ctx))) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(cause)) => Err(cause.to_string()),
        Err(payload) => {
            let text = payload
                .downcast_ref::<&str>()
                .map(|text| text.to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_default();

            Err(sprintf!("migration %d panicked: %v", migration.id, text))
        }
    }
}
