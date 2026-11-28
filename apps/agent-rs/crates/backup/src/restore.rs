use contract::{BACKUP_PART_SETUP, BackupLocation, BackupRestoreSetupResult, BackupSecrets, ConfigState, ErrorCode};
use core_modules::backup::ID;
use i18n::t;
use modules::{Context, Sink};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use sys::file;

use crate::archive::{self, hex, read_files};
use crate::manifest::{corrupt, stamp};
use crate::open::Opened;
use crate::record::Marker;
use crate::service::{Service, describe, without, write_json};

const BEFORE_FOLDER: &str = "before";

/// A configuration file is kilobytes; a setup archive over this is not one this agent wrote.
const SETUP_LIMIT: u64 = 16 << 20;

impl Service {
    pub fn restore_setup(
        &self,
        sink: Option<Sink>,
        location: &BackupLocation,
        secrets: &BackupSecrets,
        revert: bool,
    ) -> modules::Result<BackupRestoreSetupResult> {
        self.options().engine.command(ID, sink, |ctx| self.restore_setup_in(ctx, location, secrets, revert))
    }

    fn restore_setup_in(
        &self,
        ctx: &Context,
        location: &BackupLocation,
        secrets: &BackupSecrets,
        revert: bool,
    ) -> modules::Result<BackupRestoreSetupResult> {
        let earlier = self.marker(ctx);
        let restoring = earlier.is_some();
        let before = modules::remembered(ctx.sys(), self.install_path()).unwrap_or_default();

        if !before.modules.is_empty() && !revert && !restoring {
            return Err(protocol::Error::bad_request(t!("backup.restore.installed")).with_fix(t!("backup.restore.installed.fix")).into());
        }

        let backup = self.open(ctx, location, secrets)?;

        let runner = self.migrator();
        if backup.manifest.server.config_revision > runner.expected() {
            return Err(ahead(backup.manifest.server.config_revision, runner.expected()).into());
        }

        let private = backup.identity(secrets)?;
        let files = self.setup_of(&backup, private)?;

        let mut warnings = Vec::new();

        if revert {
            warnings.extend(self.stop_all(ctx));
        }

        let previous = self.project_names();

        // A second restore before the install keeps what the machine held before the first.
        let mut marker = match &earlier {
            Some(marker) => marker.clone(),
            None => Marker { started_at: stamp(self.now()), before: Some(self.keep_before(ctx)?), ..Marker::default() },
        };

        marker.id = backup.manifest.id.clone();
        marker.location = BackupLocation { key: backup.key.clone(), ..location.clone() };
        marker.revert = marker.revert || revert;

        // The marker lands before the files: a restore cut short is still one, and the next never takes its files as the machine's.
        marker.installed.clear();
        write_json(ctx, &self.paths().marker, &marker.encode())?;

        if let Err(error) = self.put_setup(ctx, &files, &runner) {
            self.put_back(ctx, &marker);
            self.forget_attempt(ctx, earlier.as_ref());

            return Err(error);
        }

        marker.installed = self.install_digest(ctx);
        write_json(ctx, &self.paths().marker, &marker.encode())?;

        let after = modules::remembered(ctx.sys(), self.install_path())?;
        let projects = self.project_names();

        let mut warned = backup.manifest.warnings.clone();
        warned.extend(warnings);

        Ok(BackupRestoreSetupResult {
            id: backup.manifest.id.clone(),
            extra: without(&before.modules, &after.modules),
            modules: after.modules,
            deferred: after.defer,
            dropped: without(&previous, &projects),
            projects,
            parts: backup.manifest.parts.iter().filter(|part| part.kind != BACKUP_PART_SETUP).cloned().collect(),
            warnings: warned,
        })
    }

    /// The restore already holds the run lock; migrating under a second lock would wait on itself.
    fn migrator(&self) -> migrate::Runner {
        let mut options = (self.options().migrate)();
        options.paths.lock.clear();

        migrate::Runner::new(options)
    }

    fn setup_of(&self, backup: &Opened, private: [u8; 32]) -> modules::Result<BTreeMap<String, Vec<u8>>> {
        let Some(part) = backup.manifest.parts.iter().find(|part| part.kind == BACKUP_PART_SETUP) else {
            return Err(corrupt(t!("backup.corrupt.setup")).into());
        };

        let staged = self.part(backup, part, private)?;
        let reader = staged.open()?;

        read_files(reader, SETUP_LIMIT).map_err(|error| corrupt(t!("backup.corrupt.part", &part.key, error.to_string())).into())
    }

    /// A project the backup does not know only leaves the registry: its folder stays.
    fn stop_all(&self, ctx: &Context) -> Option<String> {
        let error = self.options().reader.down(state::ALL, "").err()?;
        ctx.log(&format!("projects not all stopped: {error}"));

        Some(t!("backup.restore.stop", describe(error.as_ref())))
    }

    /// An abort before the install puts this configuration back.
    fn keep_before(&self, ctx: &Context) -> modules::Result<Vec<String>> {
        match ctx.sys().remove_in(&self.paths().staging, BEFORE_FOLDER, true) {
            Err(error) if !error.is_not_exist() => return Err(error.into()),
            _ => {}
        }

        let mut kept = Vec::new();

        for entry in &self.paths().setup {
            let content = match ctx.sys().read_file(&entry.path) {
                Err(error) if error.is_not_exist() => continue,
                outcome => outcome?,
            };

            lay(ctx, &self.before_path(&entry.name), &content)?;
            kept.push(entry.name.clone());
        }

        Ok(kept)
    }

    fn before_path(&self, name: &str) -> String {
        archive::join(&[&self.paths().staging, BEFORE_FOLDER, name])
    }

    fn put_setup(&self, ctx: &Context, files: &BTreeMap<String, Vec<u8>>, runner: &migrate::Runner) -> modules::Result<()> {
        for entry in &self.paths().setup {
            match files.get(&entry.name) {
                Some(content) => lay(ctx, &entry.path, content)?,
                None => {
                    file::remove(ctx, &entry.path)?;
                }
            }
        }

        let result = runner.run()?;

        match (&result.failure, result.state) {
            (_, ConfigState::Ahead) => Err(ahead(result.revision, result.expected).into()),
            (Some(failure), _) => {
                Err(protocol::Error::new(ErrorCode::MigrationRequired, t!("backup.restore.migration", failure.id, &failure.message))
                    .with_fix(t!("backup.restore.migration.fix"))
                    .into())
            }
            (None, ConfigState::Current) => Ok(()),
            (None, _) => Err(protocol::Error::new(ErrorCode::MigrationRequired, t!("backup.restore.migration.pending"))
                .with_fix(t!("backup.restore.migration.fix"))
                .into()),
        }
    }

    fn put_back(&self, ctx: &Context, marker: &Marker) {
        for entry in &self.paths().setup {
            let held = marker.before.as_ref().is_some_and(|before| before.contains(&entry.name));

            if !held {
                if let Err(error) = file::remove(ctx, &entry.path) {
                    ctx.log(&format!("{} not removed: {error}", entry.path));
                }

                continue;
            }

            let laid = ctx
                .sys()
                .read_file(&self.before_path(&entry.name))
                .map_err(modules::Error::from)
                .and_then(|content| lay(ctx, &entry.path, &content));

            if let Err(error) = laid {
                ctx.log(&format!("{} not put back: {error}", entry.path));
            }
        }
    }

    pub(crate) fn install_digest(&self, ctx: &Context) -> String {
        ctx.sys().read_file(self.install_path()).map(|content| hex(&Sha256::digest(content))).unwrap_or_default()
    }

    /// Leaves the marker as the failed setup found it: an earlier restore's, or none.
    fn forget_attempt(&self, ctx: &Context, earlier: Option<&Marker>) {
        let put = match earlier {
            Some(marker) => write_json(ctx, &self.paths().marker, &marker.encode()),
            None => self.clear_marker(ctx),
        };

        if let Err(error) = put {
            ctx.log(&format!("restore marker not put back: {error}"));
        }
    }

    /// Skipped once an install ran on the restored config; a marker without a digest is a cut-short setup, undone whole.
    pub fn abort(&self) -> modules::Result<()> {
        self.options().engine.command(ID, None, |ctx| {
            let Some(marker) = self.marker(ctx) else {
                return Ok(());
            };

            if marker.installed.is_empty() || self.install_digest(ctx) == marker.installed {
                self.put_back(ctx, &marker);
            }

            self.clear_marker(ctx)
        })
    }

    pub(crate) fn clear_marker(&self, ctx: &Context) -> modules::Result<()> {
        match ctx.sys().remove_in(&self.paths().staging, BEFORE_FOLDER, true) {
            Err(error) if !error.is_not_exist() => return Err(error.into()),
            _ => {}
        }

        file::remove(ctx, &self.paths().marker)?;

        Ok(())
    }

    pub(crate) fn project_names(&self) -> Vec<String> {
        self.options()
            .reader
            .declared_projects()
            .map(|declared| declared.into_iter().map(|project| project.name).collect())
            .unwrap_or_default()
    }
}

fn ahead(revision: i64, expected: i64) -> protocol::Error {
    protocol::Error::new(ErrorCode::BackupUnsupported, t!("backup.unsupported.revision", revision, expected))
        .with_fix(t!("backup.unsupported.fix"))
}

/// Configuration is root's alone, like everything under /etc/pupitre.
fn lay(ctx: &Context, target: &str, content: &[u8]) -> modules::Result<()> {
    ctx.sys().mkdir_all(&archive::dir(target), 0o700)?;

    Ok(file::write_atomic(ctx, target, content, 0o600)?)
}
