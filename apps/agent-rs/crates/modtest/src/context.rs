use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use contract::Manifest;
use gocompat::json::Value;
use modules::{Clock, Context, ContextOptions, Sink};
use sys::fake::{EPOCH, FakeSys};
use time::Duration;

#[derive(Default)]
pub struct Options {
    pub module: String,
    pub manifest: Manifest,
    pub values: BTreeMap<String, Value>,
    pub secrets: BTreeMap<String, String>,
    pub held: BTreeMap<String, Value>,
    pub emit: Option<Sink>,
    pub now: Option<Clock>,
}

pub fn new_context(fake: &FakeSys, options: Options) -> Context {
    let mut manifest = options.manifest;

    if manifest.id.is_empty() {
        manifest.id = options.module;
    }

    if manifest.id.is_empty() {
        manifest.id = "tool.demo".to_string();
    }

    Context::new(ContextOptions {
        now: Some(options.now.unwrap_or_else(|| clock(Duration::milliseconds(10)))),
        values: options.values,
        secrets: options.secrets,
        held: options.held,
        emit: options.emit,
        ..ContextOptions::new(Arc::new(fake.clone()), manifest)
    })
}

/// Every reading advances the clock, so step durations are deterministic and non-zero.
pub fn clock(tick: Duration) -> Clock {
    let current = Mutex::new(EPOCH);

    Arc::new(move || {
        let mut current = current.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = *current;
        *current = now + tick;

        now
    })
}

/// A module's values as the app sends them, written as a JSON object.
pub fn values(object: Value) -> BTreeMap<String, Value> {
    match object {
        Value::Object(map) => map.into_iter().collect(),
        Value::Null => BTreeMap::new(),
        other => panic!("values must be a JSON object, got {other}"),
    }
}

pub fn secrets(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}
