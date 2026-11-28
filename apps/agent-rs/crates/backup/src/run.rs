use std::collections::HashSet;
use std::io::Write;
use std::sync::atomic::Ordering;

use sha2::{Digest, Sha256};

use contract::{
    BACKUP, BACKUP_MANIFEST_KEY, BackupDeclaration, BackupExcluded, BackupKdf, BackupLocation, BackupManifest, BackupPart, BackupRunResult,
    BackupServer, counts_of,
};
use core_modules::backup::{ID, Settings, storage_refused};
use gocompat::context::Context as Channel;
use i18n::t;
use modules::{Context, Outcome, Sink};
use time::OffsetDateTime;

use crate::manifest::{encode, new_id, stamp};
use crate::part::{StreamError, upload_sealed};
use crate::record::{Last, Record};
use crate::retention::{abort_abandoned, expired, list_backups, remove};
use crate::seal::decode_key;
use crate::service::{REPLAY_RUN, Service, describe, refused, step_of, unconfigured, unnamed};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overrides {
    pub name: String,
    pub databases: Option<bool>,
    pub projects: String,
}

impl Overrides {
    fn databases(&self, settings: &Settings) -> bool {
        self.databases.unwrap_or(settings.databases)
    }

    fn projects(&self, settings: &Settings) -> String {
        if self.projects.is_empty() { settings.projects.clone() } else { self.projects.clone() }
    }
}

pub(crate) type Produce<'a> = Box<dyn FnOnce(&mut dyn Write) -> modules::Result<()> + Send + 'a>;

pub(crate) struct Source<'a> {
    pub(crate) step: String,
    pub(crate) part: BackupPart,
    pub(crate) fingerprint: String,
    pub(crate) produce: Produce<'a>,
}

pub(crate) struct Job<'a> {
    pub(crate) service: &'a Service,
    pub(crate) ctx: &'a Context,
    pub(crate) settings: Settings,
    pub(crate) client: s3::Client,
    pub(crate) server: String,
    pub(crate) id: String,
    pub(crate) key: String,
    pub(crate) recipient: [u8; 32],
    pub(crate) previous: Option<Last>,
    pub(crate) taken: HashSet<String>,
    pub(crate) parts: Vec<BackupPart>,
    pub(crate) warnings: Vec<String>,
    pub(crate) excluded: BackupExcluded,
}

struct Made {
    result: BackupRunResult,
    pending: Option<BackupDeclaration>,
    pruned: Vec<String>,
    unknown: Vec<String>,
}

impl Made {
    fn settle(self, mut record: Record) -> (BackupRunResult, Record) {
        record.pending.extend(self.pending);
        record.pending.retain(|declaration| !self.pruned.contains(&declaration.id));
        record.forgotten.extend(self.unknown);

        (self.result, record)
    }
}

impl Service {
    /// `sink` is None when nobody watches.
    pub fn run(&self, sink: Option<Sink>, trigger: &str, overrides: &Overrides) -> modules::Result<BackupRunResult> {
        self.options().engine.command(ID, sink, |ctx| self.run_in(ctx, trigger, overrides))
    }

    fn run_in(&self, ctx: &Context, trigger: &str, overrides: &Overrides) -> modules::Result<BackupRunResult> {
        let settings = Settings::read(ctx);
        if !settings.configured() {
            return Err(unconfigured().into());
        }

        let started = self.now();

        let server = self.server_id();
        if server.is_empty() {
            return Err(self.unstarted(ctx, started, unnamed().into()));
        }

        let Ok(recipient) = decode_key(&settings.recipient) else {
            return Err(self.unstarted(ctx, started, unconfigured().into()));
        };

        ctx.replaying(REPLAY_RUN);

        self.0.running.fetch_add(1, Ordering::SeqCst);
        let made = self.attempt(ctx, settings, server, recipient, trigger, overrides, started);
        self.0.running.fetch_sub(1, Ordering::SeqCst);

        made
    }

    #[allow(clippy::too_many_arguments)]
    fn attempt(
        &self,
        ctx: &Context,
        settings: Settings,
        server: String,
        recipient: [u8; 32],
        trigger: &str,
        overrides: &Overrides,
        started: OffsetDateTime,
    ) -> modules::Result<BackupRunResult> {
        let mut record = self.record(ctx);
        record.running_since = stamp(started);
        record.running_pid = i64::from(std::process::id());

        self.keep(ctx, &record)?;

        let id = new_id(started)?;
        let job = Job {
            service: self,
            ctx,
            client: self.bucket(settings.client()),
            key: format!("{}{id}", settings.server_prefix(&server)),
            settings,
            server,
            id,
            recipient,
            previous: record.last.clone(),
            taken: HashSet::new(),
            parts: Vec::new(),
            warnings: Vec::new(),
            excluded: BackupExcluded::default(),
        };

        let (recipient_text, endpoint, bucket) =
            (job.settings.recipient.clone(), job.settings.endpoint.clone(), job.settings.bucket.clone());
        let made = job.make(trigger, overrides, started);

        record.running_since.clear();
        record.running_pid = 0;
        record.last_run_at = stamp(started);

        let made = match made {
            Ok(made) => made,
            Err(error) => {
                record.last_error = describe(error.as_ref());

                if let Err(kept) = self.keep(ctx, &record) {
                    ctx.log(&format!("{} not written: {kept}", self.paths().state));
                }

                return Err(error);
            }
        };

        record.last_ok_at = record.last_run_at.clone();
        record.last_error.clear();
        record.last = Some(Last {
            id: made.result.id.clone(),
            key: made.result.key.clone(),
            bytes: made.result.bytes,
            recipient: recipient_text,
            endpoint,
            bucket,
            parts: Some(made.result.parts.clone()),
            warnings: made.result.warnings.clone(),
        });

        let (result, record) = made.settle(record);
        self.keep(ctx, &record)?;

        Ok(result)
    }

    /// Recorded so the schedule waits an interval after a failed start, not just the daemon's next turn.
    fn unstarted(&self, ctx: &Context, started: OffsetDateTime, error: modules::Error) -> modules::Error {
        let mut record = self.record(ctx);
        record.last_run_at = stamp(started);
        record.last_error = describe(error.as_ref());

        if let Err(kept) = self.keep(ctx, &record) {
            ctx.log(&format!("{} not written: {kept}", self.paths().state));
        }

        error
    }

    pub(crate) fn declare(&self, declaration: &BackupDeclaration) -> modules::Result<()> {
        Ok(self.platform()?.declare_backup(&Channel::background(), declaration)?)
    }

    pub(crate) fn forget_one(&self, id: &str) -> modules::Result<()> {
        Ok(self.platform()?.forget_backup(&Channel::background(), id)?)
    }

    /// Returns the IDs the platform could not be told about.
    pub(crate) fn forget(&self, ids: &[String]) -> Vec<String> {
        ids.iter().filter(|id| self.forget_one(id).is_err()).cloned().collect()
    }

    /// The platform is asked with no lock held, so one that does not answer never makes an install wait.
    pub(crate) fn tell(&self) {
        let Ok(owed) = self.options().engine.inspect(ID, |ctx| Ok(self.record(ctx))) else {
            return;
        };

        let declared: Vec<String> =
            owed.pending.iter().filter(|declaration| self.declare(declaration).is_ok()).map(|declaration| declaration.id.clone()).collect();

        let unknown = self.forget(&owed.forgotten);
        let told: Vec<String> = owed.forgotten.iter().filter(|id| !unknown.contains(id)).cloned().collect();

        if declared.is_empty() && told.is_empty() {
            return;
        }

        let _ = self.options().engine.command(ID, None, |ctx| {
            let mut record = self.record(ctx);
            record.pending.retain(|declaration| !declared.contains(&declaration.id));
            record.forgotten.retain(|id| !told.contains(id));

            self.keep(ctx, &record)
        });
    }
}

impl Job<'_> {
    fn make(mut self, trigger: &str, overrides: &Overrides, started: OffsetDateTime) -> modules::Result<Made> {
        self.setup().map_err(refused)?;

        if self.settings.home {
            self.home();
        }

        match overrides.databases(&self.settings) {
            true => self.databases(),
            false => self.leave_out_databases(),
        }

        self.projects(&overrides.projects(&self.settings));
        self.paths();

        let manifest = self.manifest(trigger, &overrides.name, started)?;
        let (digest, bytes) = self.write_manifest(&manifest)?;

        let declaration = self.declaration(&manifest, digest, bytes);
        let declared = self.declare(&declaration);

        let (pruned, unknown) = self.prune(&manifest.id, started);

        Ok(Made {
            result: BackupRunResult {
                id: manifest.id,
                key: self.key,
                bytes: declaration.bytes,
                parts: manifest.parts,
                warnings: self.warnings,
                declared,
            },
            pending: (!declared).then_some(declaration),
            pruned,
            unknown,
        })
    }

    /// A failed part becomes a warning and the backup goes on without it; the caller still learns it failed.
    pub(crate) fn carry(&mut self, from: Source<'_>) -> modules::Result<()> {
        let ctx = self.ctx;
        let step = from.step.clone();
        let mut failure = None;

        let stepped = ctx.step(&step, || match self.send(from) {
            Err(error) => {
                let said = describe(error.as_ref());
                failure = Some(error);

                Err(said.into())
            }
            Ok((part, copied)) => {
                self.parts.push(part);

                Ok(if copied { Outcome::Skipped } else { Outcome::Done })
            }
        });

        match stepped {
            Ok(()) => Ok(()),
            Err(error) => {
                self.warn(&step, error.as_ref());

                Err(failure.unwrap_or(error))
            }
        }
    }

    pub(crate) fn warn(&mut self, step: &str, error: &(dyn std::error::Error + 'static)) {
        self.warnings.push(t!("backup.part.failed", step, describe(error)));
    }

    fn send(&mut self, from: Source<'_>) -> modules::Result<(BackupPart, bool)> {
        let mut part = from.part;
        part.key = self.key_for(&part);
        part.fingerprint = from.fingerprint.clone();

        if let Some(earlier) = self.reusable(&from.step, &from.fingerprint) {
            let previous = self.previous.as_ref().map(|last| last.key.clone()).unwrap_or_default();

            match self.client.copy(&format!("{previous}/{}", earlier.key), &format!("{}/{}", self.key, part.key), earlier.bytes) {
                Ok(()) => {
                    (part.bytes, part.sha256) = (earlier.bytes, earlier.sha256);

                    return Ok((part, true));
                }
                Err(error) => self.ctx.log(&format!("{}: the copy of {} was refused ({error}), sent again", from.step, earlier.key)),
            }
        }

        let uploaded =
            upload_sealed(&self.client, &format!("{}/{}", self.key, part.key), &self.recipient, from.produce).map_err(|failure| {
                match failure {
                    StreamError::Producer(error) => error,
                    StreamError::Upload(s3::UploadError::Bucket(error)) => error.into(),
                    StreamError::Upload(error) => error.into(),
                }
            })?;

        (part.bytes, part.sha256) = (uploaded.bytes, uploaded.sha256);

        Ok((part, false))
    }

    fn reusable(&self, step: &str, fingerprint: &str) -> Option<BackupPart> {
        let previous = self.previous.as_ref()?;

        if fingerprint.is_empty()
            || previous.recipient != self.settings.recipient
            || previous.endpoint != self.settings.endpoint
            || previous.bucket != self.settings.bucket
        {
            return None;
        }

        previous.parts.iter().flatten().find(|earlier| step_of(earlier) == step && earlier.fingerprint == fingerprint).cloned()
    }

    fn manifest(&self, trigger: &str, name: &str, started: OffsetDateTime) -> modules::Result<BackupManifest> {
        let remembered = modules::remembered(self.ctx.sys(), self.service.install_path()).unwrap_or_default();
        let options = self.service.options();
        let revision = migrate::Runner::new((options.migrate)()).state().revision;

        Ok(BackupManifest {
            format: BACKUP.format,
            id: self.id.clone(),
            created_at: stamp(started),
            trigger: trigger.into(),
            name: name.into(),
            server: BackupServer {
                id: self.server.clone(),
                hostname: hostname(),
                arch: gocompat::goarch().into(),
                agent_version: options.agent_version.clone(),
                config_revision: revision,
            },
            recipient: self.settings.recipient.clone(),
            kdf: BackupKdf { alg: BACKUP.kdf.alg.clone(), iterations: i64::from(BACKUP.kdf.iterations), salt: self.settings.salt.clone() },
            modules: remembered.modules,
            running: options.reader.wanted(),
            parts: self.parts.clone(),
            warnings: self.warnings.clone(),
            excluded: Some(self.excluded.clone()),
        })
    }

    /// Written last, binding every part by digest: a prefix without a manifest is an upload that never finished.
    fn write_manifest(&self, manifest: &BackupManifest) -> modules::Result<(String, i64)> {
        let mut failure: Option<modules::Error> = None;
        let mut written = (String::new(), 0);

        let stepped = self.ctx.step("manifest", || {
            if let Err(error) = contract::validate_value("BackupManifest", manifest) {
                let said = error.to_string();
                failure = Some(Box::new(error));

                return Err(said.into());
            }

            let encoded = encode(manifest);

            if let Err(error) = self.client.put(&format!("{}/{BACKUP_MANIFEST_KEY}", self.key), &encoded, "application/json") {
                let said = describe(&error);
                failure = Some(storage_refused(&error).into());

                return Err(said.into());
            }

            let total = encoded.len() as i64 + manifest.parts.iter().map(|part| part.bytes).sum::<i64>();
            written = (crate::archive::hex(&Sha256::digest(&encoded)), total);

            Ok(Outcome::Done)
        });

        match stepped {
            Ok(()) => Ok(written),
            Err(error) => Err(failure.unwrap_or(error)),
        }
    }

    fn declaration(&self, manifest: &BackupManifest, digest: String, bytes: i64) -> BackupDeclaration {
        BackupDeclaration {
            id: manifest.id.clone(),
            created_at: manifest.created_at.clone(),
            trigger: manifest.trigger.clone(),
            name: manifest.name.clone(),
            bytes,
            counts: counts_of(&manifest.parts),
            config_revision: manifest.server.config_revision,
            agent_version: manifest.server.agent_version.clone(),
            recipient: manifest.recipient.clone(),
            kdf_salt: manifest.kdf.salt.clone(),
            location: BackupLocation {
                endpoint: self.settings.endpoint.clone(),
                region: self.settings.region.clone(),
                bucket: self.settings.bucket.clone(),
                key: self.key.clone(),
                path_style: self.settings.path_style,
                sha256: digest,
            },
        }
    }

    /// An unreachable platform does not undo the backup: the daemon declares it again at its next turn.
    fn declare(&self, declaration: &BackupDeclaration) -> bool {
        self.ctx.step("declare", || self.service.declare(declaration).map(|()| Outcome::Done)).is_ok()
    }

    /// Returns the pruned IDs, and those of them the platform could not be told about.
    fn prune(&mut self, current: &str, now: OffsetDateTime) -> (Vec<String>, Vec<String>) {
        let ctx = self.ctx;
        let mut pruned = Vec::new();
        let mut unknown = Vec::new();

        let stepped = ctx.step("prune", || {
            let prefix = self.settings.server_prefix(&self.server);

            let found = list_backups(&self.client, &prefix)?;

            for backup in expired(found, current, self.settings.keep, now) {
                remove(&self.client, &format!("{prefix}{}/", backup.id))?;

                if backup.manifest {
                    pruned.push(backup.id);
                }
            }

            abort_abandoned(&self.client, &prefix, now)?;

            unknown = self.service.forget(&pruned);

            Ok(if pruned.is_empty() { Outcome::Skipped } else { Outcome::Done })
        });

        if let Err(error) = stepped {
            self.warn("prune", error.as_ref());
        }

        (pruned, unknown)
    }
}

/// os.Hostname, which leaves the field empty rather than fail the backup.
fn hostname() -> String {
    let mut buffer = [0u8; 256];

    // SAFETY: gethostname writes at most the buffer's length into it.
    if unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } != 0 {
        return String::new();
    }

    let end = buffer.iter().position(|byte| *byte == 0).unwrap_or(buffer.len());

    String::from_utf8_lossy(&buffer[..end]).into_owned()
}
