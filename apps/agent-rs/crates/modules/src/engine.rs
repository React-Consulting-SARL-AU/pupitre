use std::collections::{BTreeMap, BTreeSet};
use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use contract::{Catalog, ErrorCode, InstallResult, License, Manifest, ModuleConfig, Report, UninstallResult};
use gocompat::json::{Value, is_zero};
use gocompat::time::rfc3339;
use i18n::t;
use serde::{Deserialize, Deserializer, Serialize};
use sys::lock::Held;
use sys::{Sys, file};
use time::OffsetDateTime;

use crate::context::{Run, RunOptions, panicked};
use crate::lock::{busy, lock_file};
use crate::resolve::{module_not_found, order};
use crate::validate::{field_problems, invalid_config};
use crate::{Clock, Context, Module, Registry, Result};

pub const DEFAULT_REPORT_PATH: &str = "/var/lib/pupitre/report.json";
pub const DEFAULT_LOG_PATH: &str = "/var/log/pupitre.log";
pub const DEFAULT_INSTALL_PATH: &str = "/etc/pupitre/install.json";
pub const DEFAULT_LOCK_PATH: &str = "/var/lib/pupitre/install.lock";

pub type Sink = Arc<dyn Fn(contract::StepEvent) + Send + Sync>;

pub type LicenseSource = Arc<dyn Fn() -> License + Send + Sync>;

pub struct Engine {
    pub registry: Arc<Registry>,
    pub sys: Arc<dyn Sys>,
    pub now: Option<Clock>,
    /// None reads the build's licence, as Go's nil does.
    pub license: Option<LicenseSource>,
    pub agent_version: String,
    pub report_path: String,
    pub log_path: String,
    pub install_path: String,
    /// Held across processes: a serve left behind by a dropped channel may still be installing.
    pub lock_path: String,
    /// Empty means no lock, which the tests rely on.
    pub projects_lock_path: String,
    running: Mutex<()>,
}

pub type Config = BTreeMap<String, BTreeMap<String, Value>>;

pub type Secrets = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Request {
    #[serde(default, deserialize_with = "nullable")]
    pub modules: Vec<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub config: Config,
    /// Installed without validation or Configure until a later request names them without deferring.
    #[serde(default, deserialize_with = "nullable", skip_serializing_if = "is_zero")]
    pub defer: Vec<String>,
    #[serde(default, deserialize_with = "nullable", skip_serializing_if = "is_zero")]
    pub secrets: Secrets,
    #[serde(skip)]
    pub persist: bool,
}

/// install.json as Go writes it, where `modules` may be a nil slice.
#[derive(Serialize)]
struct Stored<'a> {
    modules: Option<&'a [String]>,
    config: &'a Config,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    defer: &'a [String],
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    secrets: &'a Secrets,
}

/// A null Go wrote for a nil slice or map reads back as an empty one.
pub(crate) fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(deserializer: D) -> std::result::Result<T, D::Error> {
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

impl Request {
    pub fn deferred(&self, id: &str) -> bool {
        self.defer.iter().any(|deferred| deferred == id)
    }

    /// Unnamed modules keep their config and deferral, and unsent secrets stay: a reconfigure must not clear a password.
    pub(crate) fn completed_by(mut self, kept: &Request) -> Request {
        let mut config = kept.config.clone();
        config.extend(std::mem::take(&mut self.config));

        let mut later = self.defer.clone();
        for id in &kept.defer {
            if !self.modules.contains(id) && !later.contains(id) {
                later.push(id.clone());
            }
        }

        self.config = config;
        self.defer = later;
        self.secrets = merge_secrets(kept.secrets.clone(), &self.secrets);

        self
    }
}

impl Engine {
    pub fn new(registry: Arc<Registry>, sys: Arc<dyn Sys>) -> Engine {
        Engine {
            registry,
            sys,
            now: None,
            license: None,
            agent_version: String::new(),
            report_path: String::new(),
            log_path: String::new(),
            install_path: String::new(),
            lock_path: String::new(),
            projects_lock_path: String::new(),
            running: Mutex::new(()),
        }
    }

    pub fn catalog(&self) -> Catalog {
        Catalog { modules: self.registry.manifests(), presets: contract::PRESETS.clone() }
    }

    pub fn install(&self, request: Request, sink: Option<Sink>) -> Result<InstallResult> {
        let _running = self.acquire()?;

        let modules = self.registry.resolve(&request.modules)?;

        let r = self.new_run(&request, sink);
        let kept = self.recall(&r);
        self.refuse_installed_conflicts(&r, &modules, &kept)?;

        let request = request.completed_by(&kept);
        r.redact_all(&request.secrets);

        refuse_deferring_mandatory(&modules, &request)?;

        // Validated before the first step so a missing field never leaves the machine half-installed.
        let problems = field_problems(&modules, &request);
        if !problems.is_empty() {
            return Err(invalid_config(problems).into());
        }

        if request.persist {
            self.remember(&r, &request, &ids(&modules))?;
        }

        let mut report = self.start(&r, "install", &modules);

        for module in &modules {
            let manifest = module.manifest();
            let ctx =
                r.context(&manifest, request.config.get(&manifest.id), request.secrets.get(&manifest.id), kept.config.get(&manifest.id));
            r.following(&ctx);

            execute(&ctx, "install", || module.install(&ctx));

            if !(ctx.failed() || request.deferred(&manifest.id)) {
                execute(&ctx, "configure", || module.configure(&ctx));
            }

            settle(&r, &mut report, &ctx);
        }

        self.finish(&r, report)
    }

    pub fn upgrade(&self, mut request: Request, sink: Option<Sink>) -> Result<InstallResult> {
        let _running = self.acquire()?;

        let mut ids = request.modules.clone();
        if ids.is_empty() {
            ids = self.registry.manifests().into_iter().map(|manifest| manifest.id).collect();
        }

        let candidates = self.registry.lookup(&ids)?;

        let r = self.new_run(&request, sink);
        let recalled = self.recall(&r);

        if request.config.is_empty() {
            request.config = recalled.config.clone();
        }

        if request.secrets.is_empty() {
            request.secrets = recalled.secrets.clone();
            r.redact_all(&request.secrets);
        }

        // A deferred module's Configure would run on no answer at all, so it waits for one.
        let modules = without_deferred(self.installed_among(&r, &candidates, &recalled), &recalled.defer);
        let mut report = self.start(&r, "upgrade", &modules);

        for module in &modules {
            let manifest = module.manifest();
            let ctx = r.context(
                &manifest,
                request.config.get(&manifest.id),
                request.secrets.get(&manifest.id),
                recalled.config.get(&manifest.id),
            );
            r.following(&ctx);

            execute(&ctx, "upgrade", || module.upgrade(&ctx));

            settle(&r, &mut report, &ctx);
        }

        self.finish(&r, report)
    }

    /// However the binary was replaced, what it ships reaches the machine; a current machine runs nothing and keeps its last report.
    pub fn refresh(&self, sink: Option<Sink>) -> Result<InstallResult> {
        let _running = self.acquire()?;

        let r = self.new_run(&Request::default(), sink);
        let recalled = self.recall(&r);
        r.redact_all(&recalled.secrets);

        let installed = without_deferred(self.installed_among(&r, &self.refreshed(), &recalled), &recalled.defer);
        let behind = self.behind_among(&r, installed, &recalled);
        if behind.is_empty() {
            return Ok(InstallResult::default());
        }

        let mut report = self.start(&r, "refresh", &behind);

        for module in &behind {
            let manifest = module.manifest();
            let values = recalled.config.get(&manifest.id);
            let ctx = r.context(&manifest, values, recalled.secrets.get(&manifest.id), values);
            r.following(&ctx);

            execute(&ctx, "configure", || module.configure(&ctx));

            settle(&r, &mut report, &ctx);
        }

        self.finish(&r, report)
    }

    fn refreshed(&self) -> Vec<Arc<dyn Module>> {
        self.registry.all().into_iter().filter(|module| module.refreshed_on_start()).collect()
    }

    fn behind_among(&self, r: &Arc<Run>, installed: Vec<Arc<dyn Module>>, recalled: &Request) -> Vec<Arc<dyn Module>> {
        installed
            .into_iter()
            .filter(|module| matches!(module.check(&r.recalled(&module.manifest(), recalled)), Ok(status) if !status.configured))
            .collect()
    }

    pub fn uninstall(&self, ids: &[String], sink: Option<Sink>) -> Result<UninstallResult> {
        let _running = self.acquire()?;

        let requested = self.registry.lookup(ids)?;
        let modules = order(&as_map(&requested))?;

        let r = self.new_run(&Request::default(), sink);
        let recalled = self.recall(&r);
        r.redact_all(&recalled.secrets);

        self.refuse_foreign(&r, &modules, &recalled)?;
        self.refuse_still_required(&r, &modules, &recalled)?;

        let mut failed = Vec::new();
        let mut removed = Vec::new();

        r.log(&format!("uninstall : {}", ids_of(&modules)));

        for module in modules.iter().rev() {
            let ctx = r.recalled(&module.manifest(), &recalled);

            execute(&ctx, "uninstall", || module.uninstall(&ctx));

            if ctx.failed() {
                failed.push(ctx.module().to_string());
            } else {
                removed.push(ctx.module().to_string());
            }
        }

        self.forget(&r, &removed)?;

        Ok(UninstallResult { failed: Some(failed) })
    }

    pub fn command<T>(&self, id: &str, sink: Option<Sink>, body: impl FnOnce(&Context) -> Result<T>) -> Result<T> {
        let _running = self.acquire()?;

        self.with_siblings(id, sink, body)
    }

    /// No lock nor license: a status asked mid-install must answer, not report absent an exposure the machine holds.
    pub fn inspect<T>(&self, id: &str, body: impl FnOnce(&Context) -> Result<T>) -> Result<T> {
        self.with_siblings(id, None, body)
    }

    fn with_siblings<T>(&self, id: &str, sink: Option<Sink>, body: impl FnOnce(&Context) -> Result<T>) -> Result<T> {
        let Some(module) = self.registry.get(id) else {
            return Err(module_not_found(id).into());
        };

        let r = self.new_run(&Request::default(), sink);
        let recalled = self.recall(&r);
        r.redact_all(&recalled.secrets);

        let ctx = r.recalled(&module.manifest(), &recalled);
        r.with_siblings(self.registry.clone(), recalled);

        body(&ctx)
    }

    pub fn deferred(&self) -> Vec<String> {
        self.remembered().map(|kept| kept.defer).unwrap_or_default()
    }

    pub fn config(&self, id: &str) -> Result<ModuleConfig> {
        if self.registry.get(id).is_none() {
            return Err(module_not_found(id).into());
        }

        let mut kept = self.remembered().map_err(|error| {
            protocol::Error::new(ErrorCode::Internal, t!("engine.remembered.unreadable", self.install_path(), error.to_string()))
                .with_fix(t!("engine.remembered.unreadable.fix", self.install_path()))
        })?;

        Ok(ModuleConfig {
            id: id.to_string(),
            values: kept.config.remove(id).unwrap_or_default(),
            secrets: kept.secrets.remove(id).unwrap_or_default().into_keys().collect(),
        })
    }

    pub fn report(&self) -> Result<Report> {
        let raw = match std::fs::read(self.report_path()) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(protocol::Error::new(ErrorCode::NoReport, t!("engine.report.none"))
                    .with_fix(t!("engine.report.none.fix"))
                    .into());
            }
            Err(error) => return Err(sys::Error::io("open", self.report_path(), error).into()),
        };

        let report: Report =
            gocompat::json::unmarshal(&raw).map_err(|error| t!("engine.report.unreadable", self.report_path(), error.to_string()))?;

        // Still open with the run lock free: the process died, the kernel released the lock, the file never learnt.
        if report.finished_at.is_empty() && self.lock_free() {
            return Ok(report.interrupted(self.now()));
        }

        Ok(report)
    }

    fn lock_free(&self) -> bool {
        matches!(sys::lock::acquire(&self.lock_path), Ok(Some(_)))
    }

    fn now(&self) -> OffsetDateTime {
        match &self.now {
            Some(now) => now(),
            None => OffsetDateTime::now_utc(),
        }
    }

    pub(crate) fn acquire(&self) -> Result<Running<'_>> {
        if !self.licensed() {
            return Err(protocol::license_required().into());
        }

        let process = match self.running.try_lock() {
            Ok(process) => process,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(busy().into()),
        };

        let file = lock_file(&self.lock_path)?;

        Ok(Running { _file: file, _process: process })
    }

    pub(crate) fn licensed(&self) -> bool {
        let current = match &self.license {
            Some(license) => license(),
            None => license::current(),
        };

        matches!(current, License::Valid | License::Grace | License::Dev)
    }

    pub(crate) fn new_run(&self, request: &Request, sink: Option<Sink>) -> Arc<Run> {
        let r = Run::new(RunOptions {
            sys: self.sys.clone(),
            now: self.now.clone(),
            emit: sink,
            log_path: &self.log_path,
            projects_lock: self.projects_lock_path.clone(),
        });

        r.redact_all(&request.secrets);

        r
    }

    /// On disk from the first line: an app whose channel drops reads it back to find where the machine is.
    fn start(&self, r: &Arc<Run>, action: &str, modules: &[Arc<dyn Module>]) -> Report {
        r.log(&format!("{action} : {}", ids_of(modules)));

        let report = Report {
            started_at: rfc3339(r.now()),
            agent_version: self.agent_version.clone(),
            report_path: self.report_path().to_string(),
            ..Report::default()
        };

        r.persisting(self.report_path());
        r.settled(&report);

        report
    }

    fn finish(&self, r: &Arc<Run>, mut report: Report) -> Result<InstallResult> {
        report.finished_at = rfc3339(r.now());
        report.warned = r.warned();

        write_report(self.report_path(), &report)?;

        r.log(&format!("{} failure(s), {} warning(s), report: {}", report.failed.len(), report.warned.len(), report.report_path));

        Ok(InstallResult { failed: Some(report.failed), warned: Some(report.warned), report_path: report.report_path })
    }

    /// Accumulated so a replay from the CLI has every module, value and secret.
    fn remember(&self, r: &Arc<Run>, request: &Request, resolved: &[String]) -> Result<()> {
        let mut kept = self.recall(r);

        kept.modules = union(&kept.modules, &request.modules);
        kept.config.extend(request.config.clone());
        kept.secrets = merge_secrets(kept.secrets, &request.secrets);
        kept.defer = deferred_after(&kept.defer, request, resolved);

        // Go's union of two empty lists is a nil slice, which install.json carries as null.
        let modules = (!kept.modules.is_empty()).then_some(kept.modules.as_slice());

        self.store(r, &kept, modules)
    }

    fn forget(&self, r: &Arc<Run>, ids: &[String]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }

        let mut kept = self.recall(r);
        kept.modules = without(&kept.modules, ids);
        kept.defer = without(&kept.defer, ids);

        for id in ids {
            kept.config.remove(id);
            kept.secrets.remove(id);
        }

        self.store(r, &kept, Some(&kept.modules))
    }

    pub(crate) fn recall(&self, r: &Run) -> Request {
        self.remembered().unwrap_or_else(|error| {
            r.log(&format!("{} unreadable, ignored: {error}", self.install_path()));
            Request::default()
        })
    }

    fn remembered(&self) -> Result<Request> {
        remembered(self.sys.as_ref(), self.install_path())
    }

    fn store(&self, r: &Arc<Run>, request: &Request, modules: Option<&[String]>) -> Result<()> {
        let stored = Stored { modules, config: &request.config, defer: &request.defer, secrets: &request.secrets };
        let mut content = gocompat::json::marshal_indent(&stored, "", "  ");
        content.push(b'\n');

        let ctx = r.context(&Manifest { id: "pupitred".into(), ..Manifest::default() }, None, None, None);
        let path = self.install_path();

        if file::same(&ctx, path, &content) {
            return Ok(());
        }

        self.sys.mkdir_all(&parent(path), 0o700)?;

        Ok(file::write_atomic(&ctx, path, &content, 0o600)?)
    }

    pub(crate) fn refuse_installed_conflicts(&self, r: &Arc<Run>, selected: &[Arc<dyn Module>], recalled: &Request) -> Result<()> {
        let chosen: BTreeSet<String> = selected.iter().map(|module| module.manifest().id).collect();

        for module in selected {
            let manifest = module.manifest();

            for other in &manifest.conflicts {
                let Some(installed) = self.registry.get(other) else {
                    continue;
                };

                if chosen.contains(other) {
                    continue;
                }

                if matches!(installed.check(&r.recalled(&installed.manifest(), recalled)), Ok(status) if status.installed) {
                    return Err(protocol::Error::bad_request(t!("engine.conflict.installed", manifest.id.as_str(), other.as_str()))
                        .with_fix(t!("engine.conflict.installed.fix", other.as_str()))
                        .into());
                }
            }
        }

        Ok(())
    }

    fn refuse_still_required(&self, r: &Arc<Run>, leaving: &[Arc<dyn Module>], recalled: &Request) -> Result<()> {
        let going: BTreeSet<String> = leaving.iter().map(|module| module.manifest().id).collect();
        let ours = self.remembers_installing(recalled);

        for module in self.registry.all() {
            let manifest = module.manifest();
            if going.contains(&manifest.id) || !ours.contains(&manifest.id) {
                continue;
            }

            for required in &manifest.requires {
                if !going.contains(required) {
                    continue;
                }

                if !matches!(module.check(&r.recalled(&manifest, recalled)), Ok(status) if status.installed) {
                    break;
                }

                return Err(protocol::Error::bad_request(t!("modules.uninstall.required", required.as_str(), manifest.id.as_str()))
                    .with_fix(t!("modules.uninstall.required.fix", manifest.id.as_str()))
                    .into());
            }
        }

        Ok(())
    }

    /// A package the client installed themselves is theirs: only what install.json remembers is ours.
    fn installed_among(&self, r: &Arc<Run>, candidates: &[Arc<dyn Module>], recalled: &Request) -> Vec<Arc<dyn Module>> {
        let ours = self.remembers_installing(recalled);
        let mut installed = Vec::new();

        for module in candidates {
            let manifest = module.manifest();
            if !ours.contains(&manifest.id) {
                continue;
            }

            let ctx = r.recalled(&manifest, recalled);

            match module.check(&ctx) {
                Err(error) => ctx.warn(&t!("warn.engine.state.unreadable", error.to_string())),
                Ok(status) if status.installed => installed.push(module.clone()),
                Ok(_) => {}
            }
        }

        order(&as_map(&installed)).unwrap_or(installed)
    }

    /// install.json only carries pulled-in requirements through the modules that named them, hence the resolve.
    fn remembers_installing(&self, recalled: &Request) -> BTreeSet<String> {
        match self.registry.resolve(&recalled.modules) {
            Ok(resolved) => resolved.iter().map(|module| module.manifest().id).collect(),
            Err(_) => recalled.modules.iter().cloned().collect(),
        }
    }

    /// Installed but never remembered is the client's own; absent and unremembered is an uninstall already done.
    fn refuse_foreign(&self, r: &Arc<Run>, leaving: &[Arc<dyn Module>], recalled: &Request) -> Result<()> {
        let ours = self.remembers_installing(recalled);

        for module in leaving {
            let manifest = module.manifest();
            if ours.contains(&manifest.id) {
                continue;
            }

            if matches!(module.check(&r.recalled(&manifest, recalled)), Ok(status) if status.installed) {
                return Err(protocol::Error::bad_request(t!("engine.uninstall.foreign", manifest.id.as_str()))
                    .with_fix(t!("engine.uninstall.foreign.fix", manifest.id.as_str()))
                    .into());
            }
        }

        Ok(())
    }

    pub fn report_path(&self) -> &str {
        if self.report_path.is_empty() { DEFAULT_REPORT_PATH } else { &self.report_path }
    }

    pub fn install_path(&self) -> &str {
        if self.install_path.is_empty() { DEFAULT_INSTALL_PATH } else { &self.install_path }
    }
}

/// The engine's own lock for this process and the file lock shared with any other, released file first.
pub(crate) struct Running<'a> {
    _file: Held,
    _process: MutexGuard<'a, ()>,
}

fn settle(r: &Run, report: &mut Report, ctx: &Context) {
    report.modules.push(ctx.report());

    if ctx.failed() {
        report.failed.push(ctx.module().to_string());
    }

    r.settled(report);
}

/// The run's own record, not a change to the machine: it bypasses the engine's Sys like the journal, root-only.
pub(crate) fn write_report(path: &str, report: &Report) -> Result<()> {
    let mut encoded = gocompat::json::marshal_indent(report, "", "  ");
    encoded.push(b'\n');

    let folder = parent(path);
    DirBuilder::new().recursive(true).mode(0o755).create(&folder).map_err(|error| sys::Error::io("mkdir", &folder, error))?;

    Ok(sys::Real.write_file(path, &encoded, 0o600)?)
}

/// An unreadable or missing file is an empty request; only malformed JSON is an error.
pub fn remembered(sys: &dyn Sys, path: &str) -> Result<Request> {
    let Ok(raw) = sys.read_file(path) else {
        return Ok(Request::default());
    };

    let mut request: Request = gocompat::json::unmarshal(&raw)?;

    for values in request.config.values_mut() {
        for value in values.values_mut() {
            *value = gocompat::json::as_any(std::mem::take(value));
        }
    }

    Ok(request)
}

fn deferred_after(before: &[String], request: &Request, resolved: &[String]) -> Vec<String> {
    let (later, answered): (Vec<String>, Vec<String>) = resolved.iter().cloned().partition(|id| request.deferred(id));

    union(&without(before, &answered), &later)
}

pub(crate) fn refuse_deferring_mandatory(modules: &[Arc<dyn Module>], request: &Request) -> Result<()> {
    for module in modules {
        let manifest = module.manifest();

        if manifest.mandatory && request.deferred(&manifest.id) {
            return Err(protocol::Error::bad_request(t!("engine.defer.mandatory", manifest.id.as_str()))
                .with_fix(t!("engine.defer.mandatory.fix", manifest.id.as_str()))
                .into());
        }
    }

    Ok(())
}

fn without_deferred(modules: Vec<Arc<dyn Module>>, deferred: &[String]) -> Vec<Arc<dyn Module>> {
    modules.into_iter().filter(|module| !deferred.contains(&module.manifest().id)).collect()
}

fn execute(ctx: &Context, phase: &str, body: impl FnOnce() -> Result<()>) {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Err(error)) if !ctx.failed() => {
            ctx.fail(phase, 0, &error.to_string());
        }
        Err(payload) => {
            ctx.fail(phase, 0, &panicked(payload.as_ref()).to_string());
        }
        Ok(_) => {}
    }
}

pub(crate) fn as_map(modules: &[Arc<dyn Module>]) -> BTreeMap<String, Arc<dyn Module>> {
    modules.iter().map(|module| (module.manifest().id, module.clone())).collect()
}

fn ids(modules: &[Arc<dyn Module>]) -> Vec<String> {
    modules.iter().map(|module| module.manifest().id).collect()
}

fn ids_of(modules: &[Arc<dyn Module>]) -> String {
    ids(modules).join(", ")
}

fn union(base: &[String], extra: &[String]) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();

    for id in base.iter().chain(extra) {
        if !result.contains(id) {
            result.push(id.clone());
        }
    }

    result
}

fn without(ids: &[String], excluded: &[String]) -> Vec<String> {
    ids.iter().filter(|id| !excluded.contains(id)).cloned().collect()
}

/// Key by key: a module carries several secrets, and only one changes at a time.
fn merge_secrets(mut base: Secrets, extra: &Secrets) -> Secrets {
    for (id, values) in extra {
        base.entry(id.clone()).or_default().extend(values.clone());
    }

    base
}

fn parent(path: &str) -> String {
    match Path::new(path).parent().map(|folder| folder.to_string_lossy().into_owned()) {
        Some(folder) if !folder.is_empty() => folder,
        _ => ".".to_string(),
    }
}

#[cfg(test)]
mod stored_tests {
    use super::*;

    #[test]
    fn install_json_carries_a_nil_module_list_as_null_and_an_emptied_one_as_brackets() {
        let config = Config::new();
        let stored = |modules| {
            String::from_utf8(gocompat::json::marshal_indent(
                &Stored { modules, config: &config, defer: &[], secrets: &Secrets::new() },
                "",
                "  ",
            ))
            .unwrap()
        };

        assert_eq!(stored(None), "{\n  \"modules\": null,\n  \"config\": {}\n}");
        assert_eq!(stored(Some(&[])), "{\n  \"modules\": [],\n  \"config\": {}\n}");
    }
}
