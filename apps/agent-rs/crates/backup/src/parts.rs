use std::sync::LazyLock;

use contract::{
    BACKUP, BACKUP_DUMP_MYSQL_USERS, BACKUP_DUMP_PG_ROLES, BACKUP_DUMP_RDB, BACKUP_PART_DATABASE, BACKUP_PART_HOME, BACKUP_PART_PATH,
    BACKUP_PART_PROJECT, BACKUP_PART_SETUP, BACKUP_PROJECTS_ENV, BACKUP_PROJECTS_FULL, BACKUP_PROJECTS_NONE, BACKUP_WHOLE_SERVER,
    BackupPart, Project, database_item,
};
use i18n::t;
use modules::Context;
use regex::Regex;
use sha2::{Digest, Sha256};
use sys::user::{Input, run_with};

use crate::archive::{self, ArchiveError, ArchivedFile, Source as Tree, WHOLE, excluding_dirs, excluding_paths};
use crate::engines::{Holding, carriable};
use crate::part::feed;
use crate::run::{Job, Source};
use crate::service::{PART_SUFFIX, Service, db_step};

pub(crate) static EXTRA_PATH: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(&BACKUP.extra_path_pattern));
static UNSAFE_KEY: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must("[^A-Za-z0-9._-]+"));

impl Service {
    /// The files as they stand, and a digest of their names and contents.
    pub(crate) fn setup_files(&self, ctx: &Context) -> sys::Result<(Vec<ArchivedFile>, String)> {
        let mut files = Vec::new();
        let mut digest = Sha256::new();

        for entry in &self.paths().setup {
            let content = match ctx.sys().read_file(&entry.path) {
                Err(error) if error.is_not_exist() => continue,
                outcome => outcome?,
            };

            let modified = ctx.sys().stat(&entry.path).map(|(_, modified)| modified).unwrap_or(gocompat::time::ZERO);

            digest.update(format!("{}\0{}\0", entry.name, content.len()));
            digest.update(&content);
            files.push(ArchivedFile { name: entry.name.clone(), content, mode: 0o600, modified });
        }

        Ok((files, archive::hex(&digest.finalize())))
    }
}

impl<'a> Job<'a> {
    /// The one part a backup cannot do without: its failure stops the backup.
    pub(crate) fn setup(&mut self) -> modules::Result<()> {
        let (files, fingerprint) = match self.service.setup_files(self.ctx) {
            Ok(found) => found,
            Err(error) => {
                self.warn(BACKUP_PART_SETUP, &error);

                return Err(error.into());
            }
        };

        self.carry(Source {
            step: BACKUP_PART_SETUP.into(),
            part: BackupPart { kind: BACKUP_PART_SETUP.into(), ..BackupPart::default() },
            fingerprint,
            produce: Box::new(move |out| Ok(archive::write_files(out, &files)?)),
        })
    }

    /// Never authorized_keys: the platform writes that one.
    pub(crate) fn home(&mut self) {
        let root = self.service.paths().home.clone();

        let present: Vec<String> =
            BACKUP.home_paths.iter().filter(|entry| std::fs::symlink_metadata(archive::join(&[&root, entry])).is_ok()).cloned().collect();

        if present.is_empty() {
            return;
        }

        let tree = Tree { root, entries: present.clone(), skip: Some(excluding_paths(BACKUP.home_excluded.clone())), area: String::new() };
        self.tree(BACKUP_PART_HOME, BackupPart { kind: BACKUP_PART_HOME.into(), paths: present, ..BackupPart::default() }, tree);
    }

    /// A fingerprint that fails to read only costs a full upload instead of a copy.
    fn tree(&mut self, step: &str, part: BackupPart, tree: Tree) {
        let fingerprint = archive::fingerprint(&tree, step).unwrap_or_else(|error| {
            self.ctx.log(&format!("{step}: no fingerprint ({error}), sent whole"));

            String::new()
        });

        let _ = self.carry(Source { step: step.into(), part, fingerprint, produce: Box::new(move |out| Ok(archive::write(out, &tree)?)) });
    }

    pub(crate) fn databases(&mut self) {
        for held in self.service.holdings(self.ctx) {
            match &held.error {
                Some(error) => self.warn(&db_step(held.engine.name, BACKUP_WHOLE_SERVER), error.as_ref()),
                None => self.engine(&held),
            }
        }
    }

    /// An engine that does not answer cannot list what it holds, so it warns rather than records exclusions.
    pub(crate) fn leave_out_databases(&mut self) {
        for held in self.service.holdings(self.ctx) {
            match &held.error {
                Some(error) => self.warn(&db_step(held.engine.name, BACKUP_WHOLE_SERVER), error.as_ref()),
                None => self.excluded.databases.extend(held.items().into_iter().map(|item| item.item)),
            }
        }
    }

    /// The whole-server part (roles, accounts) goes first, and only with a database: a restored database needs its owners.
    fn engine(&mut self, held: &Holding) {
        let engine = held.engine;
        let mut going = Vec::new();

        for name in &held.names {
            let item = database_item(engine.name, name);

            if !carriable(name) {
                self.warnings.push(t!("backup.database.skipped", engine.name, name));
            } else if self.settings.leaves_out_database(&item) {
                self.excluded.databases.push(item);
            } else {
                going.push(name.clone());
            }
        }

        if let Some(whole) = &engine.whole {
            let snapshot = engine.list.is_none();
            let item = database_item(engine.name, BACKUP_WHOLE_SERVER);

            if snapshot && self.settings.leaves_out_database(&item) {
                self.excluded.databases.push(item);
            } else if snapshot || !going.is_empty() {
                let (dump, sibling) = (whole.dump, &held.sibling);

                let _ = self.carry(Source {
                    step: db_step(engine.name, BACKUP_WHOLE_SERVER),
                    part: BackupPart {
                        kind: BACKUP_PART_DATABASE.into(),
                        engine: engine.name.into(),
                        name: BACKUP_WHOLE_SERVER.into(),
                        format: whole.format.into(),
                        ..BackupPart::default()
                    },
                    fingerprint: String::new(),
                    produce: Box::new(move |out| feed(out, |writer| dump(sibling, writer))),
                });
            }
        }

        let Some(dump) = engine.dump else {
            return;
        };

        for name in going {
            let sibling = &held.sibling;

            let _ = self.carry(Source {
                step: db_step(engine.name, &name),
                part: BackupPart {
                    kind: BACKUP_PART_DATABASE.into(),
                    engine: engine.name.into(),
                    name: name.clone(),
                    format: engine.format.into(),
                    ..BackupPart::default()
                },
                fingerprint: String::new(),
                produce: Box::new(move |out| feed(out, |writer| dump(sibling, &name, writer))),
            });
        }
    }

    /// Left-out projects are recorded so a restore treats each as if it had been unticked.
    pub(crate) fn projects(&mut self, mode: &str) {
        let declared = match self.service.options().reader.declared_projects() {
            Ok(declared) => declared,
            Err(error) => {
                self.warn(BACKUP_PART_PROJECT, error.as_ref());

                return;
            }
        };

        for project in declared {
            if mode == BACKUP_PROJECTS_NONE || self.settings.leaves_out_project(&project.name) {
                self.excluded.projects.push(project.name);

                continue;
            }

            self.project(&project, mode);
        }
    }

    fn project(&mut self, project: &Project, mode: &str) {
        let step = format!("{BACKUP_PART_PROJECT}:{}", project.name);

        if !std::fs::metadata(&project.path).is_ok_and(|info| info.is_dir()) {
            self.warnings.push(t!("backup.project.missing", &project.name, &project.path));

            return;
        }

        let home = self.service.paths().home.clone();
        if let Err(error) = archive::resolve(&project.path, &home) {
            self.warnings.push(t!("backup.project.unfollowed", &project.name, &project.path, unfollowed(&error)));

            return;
        }

        let mode = if project.repo.is_empty() { BACKUP_PROJECTS_FULL } else { mode };

        let part = BackupPart {
            kind: BACKUP_PART_PROJECT.into(),
            name: project.name.clone(),
            mode: mode.into(),
            git: self.service.options().reader.held(&project.name),
            ..BackupPart::default()
        };

        let tree = if mode == BACKUP_PROJECTS_ENV {
            match self.env_files(project) {
                Ok(files) => Tree { root: project.path.clone(), entries: files, skip: None, area: home },
                Err(error) => {
                    self.warn(&step, error.as_ref());

                    return;
                }
            }
        } else {
            Tree {
                root: project.path.clone(),
                entries: vec![WHOLE.into()],
                skip: Some(excluding_dirs(BACKUP.excluded_dirs.clone())),
                area: home,
            }
        };

        self.tree(&step, part, tree);
    }

    /// Only the .env files git ignores: what a clone does not bring back.
    fn env_files(&self, project: &Project) -> modules::Result<Vec<String>> {
        let mut folders = vec![project.path.clone()];

        for process in project.processes.iter().flatten() {
            if !folders.contains(&process.path) {
                folders.push(process.path.clone());
            }
        }

        let mut candidates = Vec::new();

        for folder in &folders {
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };

            let mut names: Vec<(String, bool)> = entries
                .flatten()
                .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.file_type().is_ok_and(|kind| kind.is_file())))
                .collect();
            names.sort();

            for (name, regular) in names {
                if name.starts_with(".env") && regular {
                    let full = archive::join(&[folder, &name]);

                    if let Some(rel) = relative(&project.path, &full) {
                        candidates.push(rel);
                    }
                }
            }
        }

        if candidates.is_empty() {
            return Ok(Vec::new());
        }

        let mut argv = vec!["git".to_string(), "check-ignore".to_string(), "--".to_string()];
        argv.extend(candidates.iter().cloned());

        let input = Input { dir: project.path.clone(), ..Input::default() };

        let out = match run_with(self.ctx, &self.service.options().owner, input, &argv) {
            Err(error) if error.exit().is_some_and(|exit| exit.code == 1) => return Ok(Vec::new()),
            outcome => outcome?,
        };

        Ok(out.split('\n').map(str::trim).filter(|name| candidates.iter().any(|candidate| candidate == name)).map(str::to_string).collect())
    }

    pub(crate) fn paths(&mut self) {
        let root = self.service.paths().home.clone();

        for wanted in self.settings.extra_paths.clone() {
            let step = format!("{BACKUP_PART_PATH}:{wanted}");
            let rel = wanted.strip_suffix('/').unwrap_or(&wanted).to_string();

            if !EXTRA_PATH.is_match(&wanted) {
                self.warnings.push(t!("backup.path.refused", &wanted));

                continue;
            }

            let full = archive::join(&[&root, &rel]);

            if std::fs::symlink_metadata(&full).is_err() {
                self.warnings.push(t!("backup.path.missing", &wanted));

                continue;
            }

            if let Err(error) = archive::resolve(&full, &root) {
                self.warnings.push(t!("backup.path.unfollowed", &wanted, unfollowed(&error)));

                continue;
            }

            let tree = Tree { root: root.clone(), entries: vec![rel], skip: None, area: root.clone() };
            self.tree(&step, BackupPart { kind: BACKUP_PART_PATH.into(), path: wanted, ..BackupPart::default() }, tree);
        }
    }

    pub(crate) fn key_for(&mut self, part: &BackupPart) -> String {
        let base = match part.kind.as_str() {
            BACKUP_PART_DATABASE => match part.format.as_str() {
                BACKUP_DUMP_PG_ROLES => format!("db-{}-roles", part.engine),
                BACKUP_DUMP_MYSQL_USERS => format!("db-{}-users", part.engine),
                BACKUP_DUMP_RDB => format!("db-{}", part.engine),
                _ => format!("db-{}-{}", part.engine, part.name),
            },
            BACKUP_PART_PROJECT => format!("project-{}", part.name),
            BACKUP_PART_PATH => {
                let path = part.path.strip_suffix('/').unwrap_or(&part.path);

                format!("path-{}", path.replace('/', "-").trim_matches('-'))
            }
            _ => part.kind.clone(),
        };

        let base = UNSAFE_KEY.replace_all(&base, "-").trim_matches(|character| character == '-' || character == '.').to_string();

        let mut key = base.clone();
        let mut rank = 2;

        while self.taken.contains(&key) {
            key = format!("{base}-{rank}");
            rank += 1;
        }

        self.taken.insert(key.clone());

        key + PART_SUFFIX
    }
}

pub(crate) fn unfollowed(error: &ArchiveError) -> String {
    match error {
        ArchiveError::Outside { target, .. } => target.clone(),
        other => other.to_string(),
    }
}

/// filepath.Rel for a path known to lie under base, slash-separated.
fn relative(base: &str, full: &str) -> Option<String> {
    let base = archive::clean(base);
    let full = archive::clean(full);

    match full.strip_prefix(&base) {
        Some("") => Some(WHOLE.into()),
        Some(rest) => rest.strip_prefix('/').map(str::to_string),
        None => None,
    }
}
