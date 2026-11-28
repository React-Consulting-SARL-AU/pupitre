use std::collections::BTreeMap;
use std::io::Read;

use contract::{
    BACKUP_DUMP_PG_ROLES, BACKUP_PART_DATABASE, BACKUP_PART_HOME, BACKUP_PART_PATH, BACKUP_PART_PROJECT, BACKUP_PART_SETUP,
    BACKUP_PROJECTS_ENV, BACKUP_WHOLE_SERVER, BackupExcluded, BackupLocation, BackupManifest, BackupPart, BackupRestoreDataResult,
    BackupSecrets, ErrorCode, Project,
};
use core_modules::backup::ID;
use gocompat::context::Context as Channel;
use i18n::t;
use modules::{Context, Outcome, Sink};
use serde_json::json;
use sys::root::Root;

use crate::archive::{self, ArchiveError, Owner, extract, extract_in, lookup, make_dirs, staging, swap};
use crate::engines::{carriable, engine_named};
use crate::manifest::corrupt;
use crate::open::{Fetched, Opened};
use crate::parts::EXTRA_PATH;
use crate::service::{Service, describe, step_of};

struct Restoring<'a> {
    service: &'a Service,
    ctx: &'a Context,
    backup: Opened,
    private: [u8; 32],
    owner: Owner,
    projects: BTreeMap<String, Project>,
    brought: Vec<String>,
    result: BackupRestoreDataResult,
}

impl Service {
    pub fn restore_data(
        &self,
        sink: Option<Sink>,
        location: &BackupLocation,
        secrets: &BackupSecrets,
        keys: &[String],
        start: bool,
    ) -> modules::Result<BackupRestoreDataResult> {
        self.options().engine.command(ID, sink, |ctx| self.restore_data_in(ctx, location, secrets, keys, start))
    }

    fn restore_data_in(
        &self,
        ctx: &Context,
        location: &BackupLocation,
        secrets: &BackupSecrets,
        keys: &[String],
        start: bool,
    ) -> modules::Result<BackupRestoreDataResult> {
        let backup = self.open(ctx, location, secrets)?;
        let private = backup.identity(secrets)?;
        let chosen = choose(&backup.manifest.parts, keys)?;
        let owner = lookup(&self.options().owner)?;

        let manifest = backup.manifest.clone();
        let mut restoring = Restoring {
            service: self,
            ctx,
            backup,
            private,
            owner,
            projects: self.declared(),
            brought: Vec::new(),
            result: BackupRestoreDataResult::default(),
        };

        for part in &chosen {
            restoring.bring(part);
        }

        if let Some(marker) = self.marker(ctx)
            && !marker.revert
            && let Some(excluded) = &manifest.excluded
        {
            restoring.left_out(excluded);
        }

        restoring.settle(&manifest, start);
        restoring.private.fill(0);

        if let Err(error) = self.clear_marker(ctx) {
            ctx.log(&format!("restore marker not cleared: {error}"));
        }

        Ok(restoring.result)
    }

    fn declared(&self) -> BTreeMap<String, Project> {
        let declared = self.options().reader.declared_projects().unwrap_or_default();

        declared.into_iter().map(|project| (project.name.clone(), project)).collect()
    }
}

/// Restore order: home, Postgres roles before the databases that need them, extra paths, then projects.
fn choose(parts: &[BackupPart], keys: &[String]) -> modules::Result<Vec<BackupPart>> {
    let mut chosen = Vec::new();

    for key in keys {
        let Some(part) = parts.iter().find(|part| &part.key == key).filter(|part| part.kind != BACKUP_PART_SETUP) else {
            return Err(protocol::Error::bad_request(t!("backup.part.unknown", key)).with_fix(t!("backup.part.unknown.fix")).into());
        };

        chosen.push(part.clone());
    }

    chosen.sort_by_key(rank);

    Ok(chosen)
}

fn rank(part: &BackupPart) -> u8 {
    match () {
        () if part.kind == BACKUP_PART_HOME => 0,
        () if part.format == BACKUP_DUMP_PG_ROLES => 1,
        () if part.kind == BACKUP_PART_DATABASE => 2,
        () if part.kind == BACKUP_PART_PATH => 3,
        () => 4,
    }
}

impl Restoring<'_> {
    fn bring(&mut self, part: &BackupPart) {
        let step = step_of(part);
        self.ctx.replaying(&replay_of("backup.restore.data", Some(json!({"parts": [&part.key]}))));

        let ctx = self.ctx;
        let mut failure = None;

        let stepped = ctx.step(&step, || match self.restore(part) {
            Err(error) => {
                let said = describe(error.as_ref());
                failure = Some(said.clone());

                Err(said.into())
            }
            Ok(()) => Ok(Outcome::Done),
        });

        match stepped {
            Ok(()) => self.result.restored.push(part.key.clone()),
            Err(_) => {
                self.result.failed.push(part.key.clone());
                self.result.warnings.push(t!("backup.part.failed", &step, failure.unwrap_or_default()));
            }
        }
    }

    fn restore(&mut self, part: &BackupPart) -> modules::Result<()> {
        let staged = self.service.part(&self.backup, part, self.private)?;

        if part.kind == BACKUP_PART_DATABASE {
            return self.database(part, &staged);
        }

        let reader = staged.open()?;

        match part.kind.as_str() {
            BACKUP_PART_HOME => Ok(extract(reader, &self.service.paths().home, self.owner)?),
            BACKUP_PART_PATH => self.path(part, reader),
            _ => self.project(part, reader),
        }
    }

    /// The dump is measured first: the engine weighs its size against the disk before it drops anything.
    fn database(&self, part: &BackupPart, staged: &Fetched) -> modules::Result<()> {
        let chosen = engine_named(&part.engine).filter(|_| part.name == BACKUP_WHOLE_SERVER || carriable(&part.name));
        let Some(chosen) = chosen else {
            return Err(corrupt(t!("backup.corrupt.part", &part.key, format!("{}/{}", part.engine, part.name))).into());
        };

        let Some(sibling) = self.service.installed(self.ctx, chosen.module) else {
            return Err(protocol::Error::new(ErrorCode::ModuleNotFound, t!("backup.restore.engine", chosen.module))
                .with_fix(t!("backup.restore.engine.fix", chosen.module))
                .into());
        };

        if part.name == BACKUP_WHOLE_SERVER
            && let Some(whole) = &chosen.whole
        {
            return (whole.restore)(&sibling, staged.open()?);
        }

        let size = staged.measure()?;
        let Some(restore) = chosen.restore else {
            return Err(corrupt(t!("backup.corrupt.part", &part.key, format!("{}/{}", part.engine, part.name))).into());
        };

        restore(&sibling, &part.name, size, staged.open()?)
    }

    fn home(&self) -> modules::Result<Root> {
        Ok(Root::open(&self.service.paths().home)?)
    }

    /// Laid out beside the home first, then swapped in whole.
    fn path(&self, part: &BackupPart, reader: Box<dyn Read + Send>) -> modules::Result<()> {
        let rel = part.path.strip_suffix('/').unwrap_or(&part.path);

        if !EXTRA_PATH.is_match(&part.path) {
            return Err(corrupt(t!("backup.corrupt.part", &part.key, &part.path)).into());
        }

        let home = self.home()?;
        let staged = staging(&home, ".", "path", self.owner)?;
        let swapped = self.swap_path(&home, &staged, rel, reader);
        let _ = home.remove_all(&staged);

        swapped
    }

    fn swap_path(&self, home: &Root, staged: &str, rel: &str, reader: Box<dyn Read + Send>) -> modules::Result<()> {
        extract_in(reader, home, staged, self.owner)?;

        let target = archive::join(&[&self.service.paths().home, rel]);
        let inner = archive::join(&[staged, rel]);

        if let Ok(resolved) = self.through(&target)
            && resolved != target
        {
            return Ok(swap(home, &inner, &self.in_home(&resolved)?)?);
        }

        make_dirs(home, &archive::dir(rel), self.owner)?;

        Ok(swap(home, &inner, rel)?)
    }

    /// A folder dev linked comes back where the link leads, when that is inside the home; the link stays.
    fn through(&self, target: &str) -> Result<String, ArchiveError> {
        match std::fs::symlink_metadata(target) {
            Ok(info) if info.file_type().is_symlink() => archive::resolve(target, &self.service.paths().home),
            _ => Ok(target.to_string()),
        }
    }

    /// Full mode replaces the folder whole, unpushed work included; env mode clones, then adds the .env files.
    fn project(&mut self, part: &BackupPart, reader: Box<dyn Read + Send>) -> modules::Result<()> {
        let Some(project) = self.projects.get(&part.name).cloned() else {
            return Err(protocol::Error::new(ErrorCode::ProjectNotFound, t!("backup.restore.project", &part.name))
                .with_fix(t!("backup.restore.project.fix"))
                .into());
        };

        let destination = self.through(&project.path);

        if part.mode == BACKUP_PROJECTS_ENV {
            let within = self.in_home(&destination?)?;
            self.service.options().reader.pull(&part.name)?;

            extract_in(reader, &self.home()?, &within, self.owner)?;
            self.brought.push(part.name.clone());

            return Ok(());
        }

        let within = self.in_home(&destination.unwrap_or(project.path))?;
        let home = self.home()?;
        let parent = archive::dir(&within);

        if home.stat(&parent).is_err_and(|error| error.is_not_exist()) {
            make_dirs(&home, &parent, self.owner)?;
        }

        let staged = staging(&home, &parent, &part.name, self.owner)?;
        let swapped = extract_in(reader, &home, &staged, self.owner).and_then(|()| swap(&home, &staged, &within));
        let _ = home.remove_all(&staged);
        swapped?;

        self.brought.push(part.name.clone());

        Ok(())
    }

    /// The home's own links (a temporary folder's on macOS) spell it one more way, so both spellings are tried.
    fn in_home(&self, full: &str) -> Result<String, ArchiveError> {
        let home = &self.service.paths().home;
        let mut bases = vec![archive::clean(home)];

        if let Ok(evaluated) = std::fs::canonicalize(home) {
            bases.push(evaluated.to_string_lossy().into_owned());
        }

        let full = archive::clean(full);

        for base in bases {
            if let Some(rel) = full.strip_prefix(&base).and_then(|rest| rest.strip_prefix('/'))
                && archive::clean_name(rel).is_some_and(|clean| clean != ".")
            {
                return Ok(rel.to_string());
            }
        }

        Err(ArchiveError::Unsafe { name: full })
    }

    /// Only a fresh server acts on what the settings kept out; a server taken back to its backup keeps its own.
    fn left_out(&mut self, excluded: &BackupExcluded) {
        let reader = self.service.options().reader.clone();

        for name in &excluded.projects {
            let Some(project) = self.projects.get(name).cloned() else {
                continue;
            };

            let step = format!("{BACKUP_PART_PROJECT}:{name}");

            if project.repo.is_empty() {
                let removed = self
                    .after(&step, &replay_of("project.remove", Some(json!({"name": name}))), || reader.remove(name).map(|_| Outcome::Done));

                if removed {
                    self.projects.remove(name);
                    self.result.warnings.push(t!("backup.excluded.dropped", name));
                }

                continue;
            }

            if self.after(&step, &replay_of("project.pull", Some(json!({"name": name}))), || reader.pull(name).map(|_| Outcome::Done)) {
                self.brought.push(name.clone());
                self.result.warnings.push(t!("backup.excluded.cloned", name));
            }
        }

        for item in &excluded.databases {
            self.result.warnings.push(t!("backup.excluded.database", item));
        }
    }

    /// Gives the restored registry what project.add gives a new row, then starts what ran.
    fn settle(&mut self, manifest: &BackupManifest, start: bool) {
        let reader = self.service.options().reader.clone();
        let restore_replay = replay_of("backup.restore.data", None);

        self.after("hosts", &restore_replay, || reader.sync_hosts().map(|()| Outcome::Done));

        let projects = self.projects.clone();
        self.after("runtimes", &restore_replay, || {
            for (name, project) in &projects {
                if std::fs::metadata(&project.path).is_ok() {
                    reader.pin_runtimes(name)?;
                }
            }

            Ok(Outcome::Done)
        });

        let ctx = self.ctx;
        self.after("routes", &replay_of("tunnel.sync", None), || match exposure::resync(&|id| ctx.sibling(id))? {
            true => Ok(Outcome::Done),
            false => Ok(Outcome::Skipped),
        });

        for name in self.brought.clone() {
            self.after(&format!("install:{name}"), &replay_of("project.install", Some(json!({"name": &name}))), || {
                reader.install(&Channel::background(), &name, "", &mut |_| {}).map(|_| Outcome::Done)
            });
        }

        if start {
            self.start(manifest);
        }
    }

    fn start(&mut self, manifest: &BackupManifest) {
        let mut names: Vec<String> = Vec::new();

        for name in &manifest.running {
            if self.projects.contains_key(name) && !names.contains(name) {
                names.push(name.clone());
            }
        }

        for (name, project) in &self.projects {
            if project.boot && !names.contains(name) {
                names.push(name.clone());
            }
        }

        let reader = self.service.options().reader.clone();

        for name in names {
            if self.after(&format!("start:{name}"), &replay_of("project.up", Some(json!({"name": &name}))), || {
                reader.up(&name, "").map(|_| Outcome::Done)
            }) {
                self.result.started.push(name);
            }
        }
    }

    /// A failure is a warning with its replay, and the next step runs all the same.
    fn after(&mut self, step: &str, replay: &str, run: impl FnOnce() -> modules::Result<Outcome>) -> bool {
        self.ctx.replaying(replay);

        let mut failure = None;

        let stepped = self.ctx.step(step, || match run() {
            Err(error) => {
                let said = describe(error.as_ref());
                failure = Some(said.clone());

                Err(said.into())
            }
            Ok(outcome) => Ok(outcome),
        });

        if stepped.is_err() {
            self.result.warnings.push(t!("backup.part.failed", step, failure.unwrap_or_default()));

            return false;
        }

        true
    }
}

/// The replay is an app request: a restore's key never lands on the machine, so it has no local command.
fn replay_of(cmd: &str, params: Option<serde_json::Value>) -> String {
    match params {
        Some(params) => format!("{cmd} {}", gocompat::json::marshal_string(&params)),
        None => cmd.to_string(),
    }
}
