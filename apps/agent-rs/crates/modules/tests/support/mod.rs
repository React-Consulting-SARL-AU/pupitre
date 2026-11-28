#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use contract::{ErrorCode, License, Report, StepEvent};
use gocompat::json::Value;
use modtest::{FakeSys, clock};
use modules::{Config, Engine, Error, Registry, Request, Secrets, Sink};
use tempfile::TempDir;
use time::Duration;

pub const SECRET: &str = "s3cret-de-test";

/// The engine and the folder its report and journal live in, gone with it.
pub struct Harness {
    pub engine: Engine,
    _dir: TempDir,
}

impl std::ops::Deref for Harness {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.engine
    }
}

impl std::ops::DerefMut for Harness {
    fn deref_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }
}

pub fn new_engine(fake: &FakeSys, registry: Registry, license: Option<License>) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = Engine::new(Arc::new(registry), Arc::new(fake.clone()));

    engine.now = Some(clock(Duration::milliseconds(10)));
    engine.license = license.map(|granted| Arc::new(move || granted) as modules::LicenseSource);
    engine.agent_version = "0.0.0-test".into();
    engine.report_path = dir.path().join("report.json").to_string_lossy().into_owned();
    engine.log_path = dir.path().join("pupitre.log").to_string_lossy().into_owned();
    engine.install_path = "/etc/pupitre/install.json".into();

    Harness { engine, _dir: dir }
}

macro_rules! registry {
    ($($module:expr),* $(,)?) => {{
        let mut registry = modules::Registry::new();
        $(registry.register($module);)*

        registry
    }};
}

pub(crate) use registry;

pub fn collect() -> (Sink, Arc<Mutex<Vec<StepEvent>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let kept = events.clone();

    (Arc::new(move |event| kept.lock().unwrap().push(event)), events)
}

pub fn events(collected: &Arc<Mutex<Vec<StepEvent>>>) -> Vec<StepEvent> {
    collected.lock().unwrap().clone()
}

pub fn read_report(engine: &Engine) -> Report {
    let raw = std::fs::read(&engine.report_path).expect("report not written");
    let value = contract::decode(&raw).unwrap();

    contract::validate("ReportResult", &value)
        .unwrap_or_else(|error| panic!("report violates ReportResult: {error}\n{}", String::from_utf8_lossy(&raw)));

    gocompat::json::unmarshal(&raw).unwrap()
}

pub fn protocol_code(error: &Error) -> ErrorCode {
    match error.downcast_ref::<protocol::Error>() {
        Some(refusal) => refusal.code,
        None => panic!("expected a protocol error, got {error}"),
    }
}

pub fn request(modules: &[&str]) -> Request {
    Request { modules: modules.iter().map(|id| id.to_string()).collect(), ..Request::default() }
}

pub fn config(object: Value) -> Config {
    gocompat::json::unmarshal(&gocompat::json::marshal(&object)).unwrap()
}

pub fn secrets(module: &str, key: &str, value: &str) -> Secrets {
    BTreeMap::from([(module.to_string(), BTreeMap::from([(key.to_string(), value.to_string())]))])
}

pub fn ids(modules: &[&str]) -> Vec<String> {
    modules.iter().map(|id| id.to_string()).collect()
}
