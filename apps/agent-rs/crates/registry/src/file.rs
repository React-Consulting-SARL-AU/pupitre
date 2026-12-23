use std::collections::BTreeMap;

use contract::ErrorCode;
use gocompat::json::{RawValue, Value};
use i18n::t;
use serde::Serialize;
use sys::Context;

use crate::validate::bad;
use crate::{Error, NAME, Naming, Paths, Ports, Process, Project, ROOT_DIR, decode, scan};

pub struct File {
    pub paths: Paths,
    pub projects: Vec<Project>,
    pub domain: String,
    /// Local rows that do not read as projects, carried through every write untouched rather than lost.
    kept: Vec<Box<RawValue>>,
    /// An unparseable local file refuses every write instead of reading as an empty registry.
    problem: Option<protocol::Error>,
}

/// A None field is left unchanged; processes replaces the whole list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Patch {
    pub repo: Option<String>,
    pub dir: Option<String>,
    pub branch: Option<String>,
    pub boot: Option<bool>,
    pub runtimes: Option<BTreeMap<String, String>>,
    pub protected: Option<bool>,
    pub processes: Option<Vec<Process>>,
    /// Renames every address under the domain, those of processes included.
    pub naming: Option<Naming>,
}

struct LocalRow {
    raw: Box<RawValue>,
    project: Option<Project>,
    /// The row writes its list out, empty: a row of the older one-process shape has none, and is no bare project.
    bare: bool,
}

#[derive(Serialize)]
struct Document<'a> {
    projects: &'a [Box<RawValue>],
}

impl File {
    /// On equal names the local row wins, while the order stays that of first appearance.
    pub fn load(ctx: &dyn Context, paths: &Paths) -> File {
        let paths = paths.resolved();
        let mut loaded = File { domain: domain_of(ctx), paths: paths.clone(), projects: Vec::new(), kept: Vec::new(), problem: None };
        let mut index: BTreeMap<String, usize> = BTreeMap::new();

        for (path, local) in [(&paths.conf, false), (&paths.local, true)] {
            let Ok(raw) = sys::file::read(ctx, path) else {
                continue;
            };

            let rows = if local {
                match parse_rows(&raw) {
                    Ok(rows) => rows,
                    Err(cause) => {
                        loaded.problem = Some(unreadable(&paths, &cause));
                        said(
                            ctx,
                            &format!("{path} unreadable"),
                            &format!("{path}: unreadable, every write on the registry is refused: {cause}"),
                        );

                        continue;
                    }
                }
            } else {
                crate::parse_conf(&raw, &loaded.domain)
                    .into_iter()
                    .map(|project| LocalRow { raw: gocompat::json::null(), project: Some(project), bare: false })
                    .collect()
            };

            for row in rows {
                let project = row.project.filter(|project| {
                    NAME.is_match(&project.name)
                        && !project.path(&paths.projects).is_empty()
                        && (row.bare || !project.processes.is_empty())
                        && contained(project, &paths.projects)
                });

                let Some(mut project) = project else {
                    if local {
                        let summary = summary(&row.raw);
                        said(
                            ctx,
                            &format!("{path} row {summary}"),
                            &format!("{path}: row {summary} set aside, not a project: kept as it is"),
                        );
                        loaded.kept.push(row.raw);
                    }

                    continue;
                };

                project.local = local;

                match index.get(&project.name) {
                    Some(&at) => loaded.projects[at] = project,
                    None => {
                        index.insert(project.name.clone(), loaded.projects.len());
                        loaded.projects.push(project);
                    }
                }
            }
        }

        loaded
    }

    pub fn problem(&self) -> Option<&protocol::Error> {
        self.problem.as_ref()
    }

    pub fn get(&self, name: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.name == name)
    }

    pub fn ports(&self) -> Ports {
        self.projects.iter().flat_map(Project::ports).collect()
    }

    pub fn free_port(&self, from: i64, busy: &Ports) -> i64 {
        self.free_span(from, 1, busy)
    }

    /// The first port from which span ports in a row are neither declared nor listening; 0 when none is left.
    pub fn free_span(&self, from: i64, span: i64, busy: &Ports) -> i64 {
        let taken = self.ports();
        let mut run = 0;

        for port in from.max(crate::FIRST_PORT)..=crate::LAST_PORT {
            if taken.contains(&port) || busy.contains(&port) {
                run = 0;

                continue;
            }

            run += 1;
            if run == span.max(1) {
                return port - run + 1;
            }
        }

        0
    }

    pub fn add(&mut self, ctx: &dyn Context, project: Project) -> Result<(), Error> {
        let mut project = cleaned(project);

        self.validate(ctx, &project, "")?;
        self.check_affixed(ctx, &project)?;

        project.local = true;

        let mut rows = self.locals();
        rows.push(project.clone());

        self.write(ctx, &rows)?;
        self.projects.push(project);

        Ok(())
    }

    /// The row as the patch would leave it, validated and not yet written.
    pub fn patched(&self, ctx: &dyn Context, name: &str, patch: Patch) -> Result<Project, protocol::Error> {
        let Some(current) = self.get(name) else {
            return Err(not_found(name));
        };

        if !current.local {
            return Err(versioned(name));
        }

        let mut updated = current.clone();

        if let Some(repo) = patch.repo {
            updated.repo = repo;
        }

        if let Some(dir) = patch.dir {
            self.movable(current, &dir)?;
            updated.dir = dir;
        }

        if let Some(branch) = patch.branch {
            updated.branch = branch;
        }

        if let Some(boot) = patch.boot {
            updated.boot = boot;
        }

        if let Some(runtimes) = patch.runtimes {
            updated.runtimes = Some(runtimes);
        }

        if let Some(protected) = patch.protected {
            updated.protected = protected;
        }

        let renames = patch.processes.is_some() || patch.naming.is_some();

        if let Some(processes) = patch.processes {
            updated.processes = processes;
        }

        if let Some(naming) = patch.naming {
            naming.validate()?;
            updated.naming = Some(naming);
            updated = cleaned(updated);

            let server = Naming::of_server(ctx);
            updated.affixes(&server).rename(&mut updated.processes, &current.affixes(&server), &self.domain)?;
        }

        let updated = cleaned(updated);

        self.validate(ctx, &updated, name)?;

        if renames {
            self.check_affixed(ctx, &updated)?;
        }

        Ok(updated)
    }

    pub fn update(&mut self, ctx: &dyn Context, name: &str, patch: Patch) -> Result<Project, Error> {
        let updated = self.patched(ctx, name, patch)?;

        let rows: Vec<Project> =
            self.locals().into_iter().map(|project| if project.name == name { updated.clone() } else { project }).collect();

        self.write(ctx, &rows)?;

        for project in &mut self.projects {
            if project.name == name {
                *project = updated.clone();
            }
        }

        Ok(updated)
    }

    /// Only local rows are rewritten: the repository's rows are composed from the domain at every load.
    pub fn rehost(&mut self, ctx: &dyn Context, from: &str, to: &str) -> Result<Vec<String>, Error> {
        let mut moved = Vec::new();
        if from.is_empty() || from == to {
            return Ok(moved);
        }

        let suffix = format!(".{from}");

        for route in self
            .projects
            .iter_mut()
            .filter(|project| project.local)
            .flat_map(|project| &mut project.processes)
            .flat_map(|process| &mut process.routes)
        {
            if !route.hostname.ends_with(&suffix) {
                continue;
            }

            moved.push(route.hostname.clone());
            route.hostname = format!("{}{to}", &route.hostname[..route.hostname.len() - from.len()]);
        }

        if !moved.is_empty() {
            self.write(ctx, &self.locals())?;
        }

        moved.sort();
        self.domain = to.to_string();

        Ok(moved)
    }

    pub fn removable(&self, name: &str) -> Result<(), protocol::Error> {
        match self.get(name) {
            None => Err(not_found(name)),
            Some(project) if !project.local => Err(versioned(name)),
            Some(_) => Ok(()),
        }
    }

    pub fn remove(&mut self, ctx: &dyn Context, name: &str) -> Result<Project, Error> {
        self.removable(name)?;

        let project = self.get(name).cloned().unwrap_or_default();
        let kept: Vec<Project> = self.locals().into_iter().filter(|row| row.name != name).collect();

        self.write(ctx, &kept)?;

        Ok(project)
    }

    fn locals(&self) -> Vec<Project> {
        self.projects.iter().filter(|project| project.local).cloned().collect()
    }

    fn write(&self, ctx: &dyn Context, rows: &[Project]) -> Result<(), Error> {
        if let Some(problem) = &self.problem {
            return Err(problem.clone().into());
        }

        let entries: Vec<Box<RawValue>> = rows
            .iter()
            .map(|row| String::from_utf8_lossy(&gocompat::json::marshal(row)).into_owned())
            .chain(self.kept.iter().map(|raw| scan::compact(raw.get())))
            .map(|entry| RawValue::from_string(entry).unwrap_or_else(|_| gocompat::json::null()))
            .collect();

        let mut encoded = gocompat::json::marshal_indent(&Document { projects: &entries }, "", "  ");
        encoded.push(b'\n');

        sys::file::write_atomic(ctx, &self.paths.resolved().local, &encoded, 0o600)?;

        Ok(())
    }
}

/// The registry is read at every snapshot, so a problem is logged once per session rather than every few seconds.
fn said(ctx: &dyn Context, key: &str, line: &str) {
    let _ = ctx.once(&format!("registry: {key}"), &mut || {
        ctx.log(line);

        Ok(())
    });
}

fn unreadable(paths: &Paths, cause: &str) -> protocol::Error {
    let fix = if paths.backups.is_empty() {
        t!("registry.local.unreadable.fix", &paths.local)
    } else {
        t!("registry.local.unreadable.backups.fix", &paths.local, &paths.backups)
    };

    bad(t!("registry.local.unreadable", &paths.local, cause), fix)
}

fn summary(raw: &RawValue) -> String {
    let named = serde_json::from_str::<Value>(raw.get()).ok().as_ref().and_then(decode::name).unwrap_or_default();
    if !named.is_empty() {
        return gocompat::fmt::quote(&named);
    }

    let text = raw.get().as_bytes();
    if text.len() > 60 {
        return format!("{}…", gocompat::utf8::lossy(&text[..60]));
    }

    raw.get().to_string()
}

fn domain_of(ctx: &dyn Context) -> String {
    sys::env::get(ctx, sys::env::DOMAIN_KEY).ok().flatten().unwrap_or_default()
}

/// Rows that are not projects are dropped here; load keeps them for the next write.
pub fn parse_local(raw: &[u8]) -> Result<Vec<Project>, String> {
    Ok(parse_rows(raw)?.into_iter().filter_map(|row| row.project).collect())
}

/// json.Unmarshal into struct{ Projects []json.RawMessage }, refusing in encoding/json's own words.
fn parse_rows(raw: &[u8]) -> Result<Vec<LocalRow>, String> {
    if let Some(syntax) = scan::syntax_error(raw) {
        return Err(syntax);
    }

    let text = gocompat::utf8::lossy(raw);

    let fields: BTreeMap<String, Box<RawValue>> = match kind(&text) {
        "null" => return Ok(Vec::new()),
        "object" => serde_json::from_str(&text).map_err(|error| error.to_string())?,
        other => return Err(format!("json: cannot unmarshal {other} into Go value of type registry.document")),
    };

    let projects =
        fields.get("projects").or_else(|| fields.iter().rev().find(|(key, _)| decode::folds_to(key, "projects")).map(|(_, raw)| raw));

    let entries: Vec<Box<RawValue>> = match projects.map(|raw| (kind(raw.get()), raw)) {
        None | Some(("null", _)) => return Ok(Vec::new()),
        Some(("array", raw)) => serde_json::from_str(raw.get()).map_err(|error| error.to_string())?,
        Some((other, _)) => {
            return Err(format!("json: cannot unmarshal {other} into Go struct field document.projects of type []json.RawMessage"));
        }
    };

    Ok(entries
        .into_iter()
        .map(|raw| {
            let value = serde_json::from_str::<Value>(raw.get()).ok();
            let bare = value.as_ref().and_then(|value| value.get("processes")).and_then(Value::as_array).is_some_and(Vec::is_empty);
            let project = value.and_then(|value| decode::project(&value).ok()).map(normalized);

            LocalRow { raw, project, bare }
        })
        .collect())
}

fn kind(json: &str) -> &'static str {
    match json.trim_start().as_bytes().first() {
        Some(b'{') => "object",
        Some(b'[') => "array",
        Some(b'"') => "string",
        Some(b't' | b'f') => "bool",
        Some(b'n') => "null",
        _ => "number",
    }
}

fn normalized(mut project: Project) -> Project {
    for process in &mut project.processes {
        if process.dir.is_empty() {
            process.dir = ROOT_DIR.to_string();
        }

        if process.port_span == 0 {
            process.port_span = 1;
        }
    }

    project
}

/// The local file stores plain values, never the "-" placeholders of the repository's format.
fn cleaned(mut project: Project) -> Project {
    project.repo = crate::value(&project.repo);
    project.branch = crate::value(&project.branch);
    project.runtimes.get_or_insert_default();
    project.naming = project.naming.filter(|naming| !naming.is_empty());

    for process in &mut project.processes {
        process.install = crate::value(&process.install);

        if process.dir.is_empty() {
            process.dir = ROOT_DIR.to_string();
        }

        if process.host.is_empty() {
            process.host = crate::LOOPBACK.to_string();
        }

        if process.port_span == 0 {
            process.port_span = 1;
        }
    }

    project
}

fn contained(project: &Project, projects: &str) -> bool {
    let path = project.path(projects);

    project.processes.iter().all(|process| !process.path(&path).is_empty())
}

pub fn not_found(name: &str) -> protocol::Error {
    protocol::Error::new(ErrorCode::ProjectNotFound, t!("registry.project.unknown", name)).with_fix(t!("registry.project.unknown.fix"))
}

fn versioned(name: &str) -> protocol::Error {
    protocol::Error::new(ErrorCode::BadRequest, t!("registry.project.versioned", name)).with_fix(t!("registry.project.versioned.fix"))
}
