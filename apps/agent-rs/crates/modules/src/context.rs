use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use contract::{Manifest, ModuleReport, ModuleStatus, Report, ReportStep, StepEvent, StepStatus};
use gocompat::json::Value;
use i18n::t;
use sys::Sys;
use time::{Duration, OffsetDateTime};

use crate::engine::{Request, Sink, remembered, write_report};
use crate::journal::Journal;
use crate::{Clock, Error, Outcome, Registry, Result, StepError, replay};

pub struct ContextOptions {
    pub sys: Arc<dyn Sys>,
    pub now: Option<Clock>,
    pub manifest: Manifest,
    pub values: BTreeMap<String, Value>,
    pub secrets: BTreeMap<String, String>,
    pub held: BTreeMap<String, Value>,
    pub emit: Option<Sink>,
    pub log_path: String,
    /// For a reader without an engine: the module is read on what the machine remembers, never on manifest defaults.
    pub install_path: String,
    /// Empty means no lock.
    pub projects_lock_path: String,
}

impl ContextOptions {
    pub fn new(sys: Arc<dyn Sys>, manifest: Manifest) -> ContextOptions {
        ContextOptions {
            sys,
            now: None,
            manifest,
            values: BTreeMap::new(),
            secrets: BTreeMap::new(),
            held: BTreeMap::new(),
            emit: None,
            log_path: String::new(),
            install_path: String::new(),
            projects_lock_path: String::new(),
        }
    }
}

pub struct Context {
    manifest: Manifest,
    values: BTreeMap<String, Value>,
    secrets: BTreeMap<String, String>,
    /// What install.json says the installed module already runs on.
    held: BTreeMap<String, Value>,
    run: Arc<Run>,
    serial: u64,
    progress: Mutex<Progress>,
}

#[derive(Default)]
struct Progress {
    steps: Vec<ReportStep>,
    failed: bool,
    warned: bool,
    /// Rides on the next step to close.
    warning: String,
    open: String,
    /// Empty means the module's install replays a failed step.
    replay: String,
}

impl Context {
    pub fn new(options: ContextOptions) -> Context {
        let run = Run::new(RunOptions {
            sys: options.sys.clone(),
            now: options.now,
            emit: options.emit,
            log_path: &options.log_path,
            projects_lock: options.projects_lock_path,
        });

        if !options.install_path.is_empty() {
            let remembered = remembered(options.sys.as_ref(), &options.install_path).unwrap_or_else(|error| {
                run.log(&format!("{} unreadable, ignored: {error}", options.install_path));
                Request::default()
            });

            run.redact_all(&remembered.secrets);

            return run.recalled(&options.manifest, &remembered);
        }

        run.redact_all(&BTreeMap::from([(options.manifest.id.clone(), options.secrets.clone())]));

        run.context(&options.manifest, Some(&options.values), Some(&options.secrets), Some(&options.held))
    }

    fn lock(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn module(&self) -> &str {
        &self.manifest.id
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn sys(&self) -> &dyn Sys {
        self.run.sys.as_ref()
    }

    pub fn now(&self) -> OffsetDateTime {
        self.run.now()
    }

    pub fn log(&self, line: &str) {
        self.run.journal.log(&self.manifest.id, line);
    }

    pub fn redact(&self, text: &str) -> String {
        self.run.journal.redact(text)
    }

    pub fn once(&self, key: &str, body: impl FnOnce() -> Result<()>) -> Result<()> {
        self.run.once(key, body)
    }

    pub fn projects_lock(&self) -> &str {
        &self.run.projects_lock
    }

    pub fn replay(&self) -> String {
        let own = self.lock().replay.clone();
        if !own.is_empty() {
            return own;
        }

        replay(&self.manifest.id)
    }

    pub fn replaying(&self, command: &str) {
        self.lock().replay = command.to_string();
    }

    /// For secrets learnt mid-run, such as a key read from a secret line.
    pub fn hide(&self, secrets: &[&str]) {
        for secret in secrets {
            if !secret.trim().is_empty() {
                self.run.journal.hide(secret);
            }
        }
    }

    /// Only a command run carries a registry: a module's own install steps never reach for a sibling.
    pub fn sibling(&self, id: &str) -> Option<Context> {
        let siblings = self.run.siblings.get()?;
        let module = siblings.registry.get(id)?;

        Some(self.run.recalled(&module.manifest(), &siblings.remembered))
    }

    pub fn value(&self, key: &str) -> Value {
        if let Some(value) = self.values.get(key)
            && !value.is_null()
        {
            return value.clone();
        }

        self.manifest.fields.iter().find(|field| field.key == key).and_then(|field| field.default.clone()).unwrap_or(Value::Null)
    }

    pub fn string(&self, key: &str) -> String {
        contract::string_of(&self.value(key))
    }

    pub fn int(&self, key: &str) -> i64 {
        as_int(&self.value(key))
    }

    pub fn held(&self, key: &str) -> Value {
        self.held.get(key).cloned().unwrap_or(Value::Null)
    }

    pub fn bool(&self, key: &str) -> bool {
        match self.value(key) {
            Value::Bool(flag) => flag,
            Value::String(text) => text == "true",
            _ => false,
        }
    }

    pub fn string_list(&self, key: &str) -> Vec<String> {
        match self.value(key) {
            Value::Array(items) => items.iter().map(contract::string_of).collect(),
            Value::String(text) if !text.trim().is_empty() => vec![text],
            _ => Vec::new(),
        }
    }

    pub fn secret(&self, key: &str) -> String {
        self.secrets.get(key).cloned().unwrap_or_default()
    }

    /// The secret line is a flat map of strings, so a list arrives as "<key>.0", "<key>.1"…
    pub fn secret_list(&self, key: &str) -> Vec<String> {
        listed(&self.secrets, key)
    }

    pub fn step(&self, name: &str, body: impl FnOnce() -> Result<Outcome>) -> Result<()> {
        let started = self.run.mark();
        self.lock().open = name.to_string();
        self.emit(name, StepStatus::Start, 0, "", "");

        let outcome = guard(body);
        let ms = self.run.elapsed_ms(started);

        let status = match outcome {
            Err(error) => return Err(self.fail(name, ms, &error.to_string()).into()),
            Ok(Outcome::Failed) => return Err(self.fail(name, ms, &t!("modules.step.failed")).into()),
            Ok(Outcome::Skipped) => StepStatus::Skip,
            Ok(Outcome::Done) => StepStatus::Ok,
        };

        let warning = {
            let mut progress = self.lock();
            let warning = std::mem::take(&mut progress.warning);

            progress.open.clear();
            progress.steps.push(ReportStep { step: name.to_string(), status, ms, message: warning.clone(), ..ReportStep::default() });

            warning
        };

        self.emit(name, status, ms, "", &warning);
        self.log(&format!("{} {name}", marker(status)));

        Ok(())
    }

    pub(crate) fn fail(&self, name: &str, ms: i64, cause: &str) -> StepError {
        let message = self.run.journal.redact(cause);
        let replay = self.replay();

        {
            let mut progress = self.lock();
            progress.failed = true;
            progress.open.clear();
            progress.steps.push(ReportStep {
                step: name.to_string(),
                status: StepStatus::Fail,
                ms,
                replay: replay.clone(),
                message: message.clone(),
            });
        }

        self.emit(name, StepStatus::Fail, ms, &replay, &message);
        self.log(&format!("✗ {name} : {message}"));
        self.log(&t!("modules.step.replay", replay.as_str()));

        StepError { module: self.manifest.id.clone(), step: name.to_string(), message, replay }
    }

    pub fn warn(&self, message: &str) {
        let redacted = self.run.journal.redact(message);

        let first = {
            let mut progress = self.lock();
            let first = !progress.warned;

            progress.warned = true;
            progress.warning = format!("{}\n{redacted}", progress.warning).trim().to_string();

            first
        };

        if first {
            self.run.lock().warned.push(self.manifest.id.clone());
        }

        self.log(&format!("! {message}"));
    }

    pub fn events(&self) -> Vec<StepEvent> {
        self.run.lock().events.clone()
    }

    pub fn output(&self) -> Vec<String> {
        self.run.journal.lines()
    }

    pub(crate) fn failed(&self) -> bool {
        self.lock().failed
    }

    fn emit(&self, step: &str, status: StepStatus, ms: i64, replay: &str, message: &str) {
        let event = StepEvent {
            module: self.manifest.id.clone(),
            step: step.to_string(),
            status,
            ms,
            replay: replay.to_string(),
            message: message.to_string(),
        };

        if status != StepStatus::Start {
            self.run.lock().events.push(event.clone());
        }

        self.run.progress(self);

        if let Some(emit) = &self.run.emit {
            emit(event);
        }
    }

    fn snapshot(&self) -> ModuleReport {
        let progress = self.lock();
        let mut steps = progress.steps.clone();

        if !progress.open.is_empty() {
            steps.push(ReportStep { step: progress.open.clone(), status: StepStatus::Start, ..ReportStep::default() });
        }

        ModuleReport { id: self.manifest.id.clone(), status: progress.status(), steps }
    }

    pub(crate) fn report(&self) -> ModuleReport {
        let mut progress = self.lock();
        let warning = std::mem::take(&mut progress.warning);

        if !warning.is_empty() {
            match progress.steps.last_mut() {
                Some(last) if last.message.is_empty() => last.message = warning,
                _ => progress.steps.push(ReportStep {
                    step: "warning".into(),
                    status: StepStatus::Ok,
                    message: warning,
                    ..ReportStep::default()
                }),
            }
        }

        ModuleReport { id: self.manifest.id.clone(), status: progress.status(), steps: progress.steps.clone() }
    }
}

impl sys::Context for Context {
    fn sys(&self) -> &dyn Sys {
        Context::sys(self)
    }

    fn log(&self, line: &str) {
        Context::log(self, line);
    }

    fn once(&self, key: &str, body: &mut dyn FnMut() -> sys::Result<()>) -> sys::Result<()> {
        self.run.once(key, body)
    }
}

impl Progress {
    fn status(&self) -> ModuleStatus {
        if self.failed {
            return ModuleStatus::Fail;
        }

        if self.warned {
            return ModuleStatus::Warn;
        }

        if !self.steps.is_empty() && self.steps.iter().all(|step| step.status == StepStatus::Skip) {
            return ModuleStatus::Skip;
        }

        ModuleStatus::Ok
    }
}

pub(crate) fn as_int(value: &Value) -> i64 {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| number.as_f64().map(|float| float as i64)).unwrap_or_default(),
        Value::String(text) => text.parse().unwrap_or_default(),
        _ => 0,
    }
}

/// One value under the key, then every rank "<key>.0", "<key>.1"… until the first missing one.
pub(crate) fn listed(secrets: &BTreeMap<String, String>, key: &str) -> Vec<String> {
    let single = secrets.get(key).filter(|value| !value.trim().is_empty()).cloned();
    let ranked = (0..).map_while(|rank| secrets.get(&format!("{key}.{rank}"))).filter(|value| !value.trim().is_empty()).cloned();

    single.into_iter().chain(ranked).collect()
}

fn guard(body: impl FnOnce() -> Result<Outcome>) -> Result<Outcome> {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|payload| Err(panicked(payload.as_ref())))
}

pub(crate) fn panicked(payload: &(dyn std::any::Any + Send)) -> Error {
    let text = payload.downcast_ref::<&str>().map(|text| text.to_string()).or_else(|| payload.downcast_ref::<String>().cloned());

    t!("engine.step.panic", text.unwrap_or_default()).into()
}

fn marker(status: StepStatus) -> &'static str {
    if status == StepStatus::Skip { "·" } else { "✓" }
}

fn milliseconds(elapsed: Duration) -> i64 {
    elapsed.whole_milliseconds() as i64
}

#[derive(Clone, Copy)]
pub(crate) struct Mark {
    wall: OffsetDateTime,
    monotonic: Instant,
}

pub(crate) struct Run {
    sys: Arc<dyn Sys>,
    now: Clock,
    /// Go's time.Now carries a monotonic reading, so a step's duration survives an NTP step or a suspended VM.
    real_clock: bool,
    emit: Option<Sink>,
    journal: Journal,
    projects_lock: String,
    /// Set for command runs only, for reading siblings.
    siblings: OnceLock<Siblings>,
    serials: AtomicU64,
    state: Mutex<RunState>,
}

struct Siblings {
    registry: Arc<Registry>,
    remembered: Request,
}

#[derive(Default)]
struct RunState {
    done: BTreeSet<String>,
    events: Vec<StepEvent>,
    warned: Vec<String>,
    /// Persisted before every step event so the report is never behind what the channel was told.
    written: Report,
    current: Option<u64>,
    report_path: Option<String>,
}

pub(crate) struct RunOptions<'a> {
    pub sys: Arc<dyn Sys>,
    pub now: Option<Clock>,
    pub emit: Option<Sink>,
    pub log_path: &'a str,
    pub projects_lock: String,
}

impl Run {
    pub(crate) fn new(options: RunOptions) -> Arc<Run> {
        let real_clock = options.now.is_none();
        let now = options.now.unwrap_or_else(|| Arc::new(OffsetDateTime::now_utc));

        Arc::new(Run {
            sys: options.sys,
            journal: Journal::open(options.log_path, now.clone()),
            now,
            real_clock,
            emit: options.emit,
            projects_lock: options.projects_lock,
            siblings: OnceLock::new(),
            serials: AtomicU64::new(0),
            state: Mutex::default(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, RunState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn now(&self) -> OffsetDateTime {
        (self.now)()
    }

    pub(crate) fn mark(&self) -> Mark {
        Mark { wall: self.now(), monotonic: Instant::now() }
    }

    pub(crate) fn elapsed_ms(&self, mark: Mark) -> i64 {
        if self.real_clock {
            return mark.monotonic.elapsed().as_millis() as i64;
        }

        milliseconds(self.now() - mark.wall)
    }

    pub(crate) fn log(&self, text: &str) {
        self.journal.log("pupitred", text);
    }

    pub(crate) fn with_siblings(&self, registry: Arc<Registry>, remembered: Request) {
        let _ = self.siblings.set(Siblings { registry, remembered });
    }

    pub(crate) fn warned(&self) -> Vec<String> {
        self.lock().warned.clone()
    }

    pub(crate) fn persisting(&self, report_path: &str) {
        self.lock().report_path = Some(report_path.to_string());
    }

    pub(crate) fn following(&self, ctx: &Context) {
        self.lock().current = Some(ctx.serial);
    }

    pub(crate) fn settled(&self, report: &Report) {
        {
            let mut state = self.lock();
            state.written = report.clone();
            state.current = None;
        }

        self.persist(None);
    }

    fn progress(&self, ctx: &Context) {
        let followed = {
            let state = self.lock();
            state.report_path.is_some() && state.current == Some(ctx.serial)
        };

        if followed {
            self.persist(Some(ctx));
        }
    }

    fn persist(&self, current: Option<&Context>) {
        let current = current.map(|ctx| (ctx.snapshot(), ctx.failed(), ctx.module().to_string()));

        let (mut report, path) = {
            let state = self.lock();
            let Some(path) = state.report_path.clone() else {
                return;
            };

            (Report { warned: state.warned.clone(), ..state.written.clone() }, path)
        };

        if let Some((snapshot, failed, id)) = current {
            report.modules.push(snapshot);

            if failed {
                report.failed.push(id);
            }
        }

        if let Err(error) = write_report(&path, &report) {
            self.log(&format!("report not written: {error}"));
        }
    }

    pub(crate) fn context(
        self: &Arc<Run>,
        manifest: &Manifest,
        values: Option<&BTreeMap<String, Value>>,
        secrets: Option<&BTreeMap<String, String>>,
        held: Option<&BTreeMap<String, Value>>,
    ) -> Context {
        Context {
            manifest: manifest.clone(),
            values: contract::normalize_values(manifest, values.unwrap_or(&BTreeMap::new())),
            secrets: secrets.cloned().unwrap_or_default(),
            held: held.cloned().unwrap_or_default(),
            run: self.clone(),
            serial: self.serials.fetch_add(1, Ordering::Relaxed),
            progress: Mutex::default(),
        }
    }

    pub(crate) fn recalled(self: &Arc<Run>, manifest: &Manifest, remembered: &Request) -> Context {
        let values = remembered.config.get(&manifest.id);

        self.context(manifest, values, remembered.secrets.get(&manifest.id), values)
    }

    pub(crate) fn redact_all(&self, secrets: &BTreeMap<String, BTreeMap<String, String>>) {
        for value in secrets.values().flat_map(BTreeMap::values) {
            if !value.trim().is_empty() {
                self.journal.hide(value);
            }
        }
    }

    fn once<E>(&self, key: &str, body: impl FnOnce() -> std::result::Result<(), E>) -> std::result::Result<(), E> {
        if self.lock().done.contains(key) {
            return Ok(());
        }

        body()?;
        self.lock().done.insert(key.to_string());

        Ok(())
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    fn run(now: Option<Clock>) -> Arc<Run> {
        Run::new(RunOptions { sys: Arc::new(sys::fake::FakeSys::new()), now, emit: None, log_path: "", projects_lock: String::new() })
    }

    #[test]
    fn a_step_on_the_real_clock_ignores_a_wall_clock_jump() {
        let run = run(None);
        let jumped = Mark { wall: OffsetDateTime::now_utc() - Duration::hours(1), monotonic: Instant::now() };

        assert!(run.elapsed_ms(jumped) < 1000);
    }

    #[test]
    fn a_step_on_an_injected_clock_reads_that_clock() {
        let run = run(Some(Arc::new(|| OffsetDateTime::UNIX_EPOCH + Duration::seconds(90))));
        let mark = Mark { wall: OffsetDateTime::UNIX_EPOCH, monotonic: Instant::now() };

        assert_eq!(run.elapsed_ms(mark), 90_000);
    }
}
