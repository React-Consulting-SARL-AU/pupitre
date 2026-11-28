use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, LazyLock};

use contract::{ConfigRevision, License, enumeration};
use gocompat::context;
use gocompat::json::{RawValue, Value};
use i18n::t;
use serde::Serialize;
use time::OffsetDateTime;

mod errors;
mod serve;
mod session;

pub use errors::{Error, license_required, migration_required};

pub type Raw = Box<RawValue>;

type Handler = Box<dyn Fn(&Context, &str) -> Result<Raw, Error> + Send + Sync>;

pub struct Options {
    pub agent_version: String,
    pub license: Option<license::Source>,
    /// None means no ledger to consult: commands are then gated by the license alone.
    pub config: Option<Arc<dyn Fn() -> ConfigRevision + Send + Sync>>,
    pub server_id: Option<Arc<dyn Fn() -> String + Send + Sync>>,
    pub now: Arc<dyn Fn() -> OffsetDateTime + Send + Sync>,
    /// The passwordless sudo session: refuses what the contract reserves for --privileged.
    pub limited: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            agent_version: String::new(),
            license: None,
            config: None,
            server_id: None,
            now: Arc::new(OffsetDateTime::now_utc),
            limited: false,
        }
    }
}

pub struct Server {
    options: Options,
    handlers: BTreeMap<String, Handler>,
}

/// An event's fields, each encoded as it comes: the line is a Go map, sorted by key.
#[derive(Default)]
pub struct Fields(BTreeMap<String, Raw>);

impl Fields {
    pub fn new() -> Fields {
        Fields::default()
    }

    pub fn with<T: Serialize + ?Sized>(mut self, key: &str, value: &T) -> Fields {
        self.0.insert(key.to_string(), gocompat::json::raw(value));

        self
    }

    /// contract.ToJSONValue of a struct: its fields become the event's, every nested object sorted as a Go map.
    pub fn of<T: Serialize + ?Sized>(value: &T) -> Fields {
        let Value::Object(object) = gocompat::json::to_value(value) else {
            return Fields::default();
        };

        Fields(object.iter().map(|(key, value)| (key.clone(), gocompat::json::raw(value))).collect())
    }

    pub fn get(&self, key: &str) -> Option<&RawValue> {
        self.0.get(key).map(AsRef::as_ref)
    }
}

pub type Sink = Arc<dyn Fn(&str, Fields) + Send + Sync>;

pub struct Context {
    pub id: i64,
    /// The line that followed a request announcing `secrets_stdin`, as written.
    pub secrets: Option<String>,
    sink: Option<Sink>,
    channel: context::Context,
    greeted: Option<Arc<std::sync::atomic::AtomicBool>>,
}

impl Context {
    /// Done when the session's input ends or its output breaks; a command that must outlive the session never asks.
    pub fn channel(&self) -> &context::Context {
        &self.channel
    }

    pub fn emit(&self, event: &str, fields: Fields) {
        if let Some(sink) = &self.sink {
            sink(event, fields);
        }
    }

    /// For an emitter that outlives this borrow, such as the one a modules run keeps.
    pub fn sink(&self) -> Option<Sink> {
        self.sink.clone()
    }

    /// A context with no session behind it, for tests and for commands run on the machine.
    pub fn detached(emit: Option<Sink>) -> Context {
        Context { id: 0, secrets: None, sink: emit, channel: context::Context::background(), greeted: None }
    }
}

static MIGRATION_COMMANDS: LazyLock<Vec<String>> = LazyLock::new(|| enumeration("MigrationCommands"));

fn allowed_while_migrating(cmd: &str) -> bool {
    MIGRATION_COMMANDS.iter().any(|allowed| allowed == cmd)
}

/// Answered by the server itself, registered before any other.
const BUILTIN: [&str; 2] = ["hello", "ping"];

impl Server {
    pub fn new(options: Options) -> Server {
        Server { options, handlers: BTreeMap::new() }
    }

    /// Panics on a command outside the contract or registered twice, as Go's Register does at start.
    pub fn register<T, F>(&mut self, cmd: &str, handler: F)
    where
        T: Serialize,
        F: Fn(&Context, &str) -> Result<T, Error> + Send + Sync + 'static,
    {
        if contract::definition(&contract::params_definition(cmd)).is_none() {
            panic!("protocol: {} is not a command of the contract", gocompat::fmt::quote(cmd));
        }

        if self.has(cmd) {
            panic!("protocol: {} is already registered", gocompat::fmt::quote(cmd));
        }

        self.handlers.insert(cmd.to_string(), Box::new(move |ctx, raw| handler(ctx, raw).map(|result| gocompat::json::raw(&result))));
    }

    pub fn has(&self, cmd: &str) -> bool {
        BUILTIN.contains(&cmd) || self.handlers.contains_key(cmd)
    }

    /// Resolved per command so a long-lived session reopens as soon as the platform is back.
    pub fn license(&self) -> license::State {
        match &self.options.license {
            Some(source) => source(),
            None => license::State { license: License::Dev, enrolled: true },
        }
    }

    /// Resolved per command so a migration run mid-session reopens it without a reconnection.
    pub fn config(&self) -> ConfigRevision {
        match &self.options.config {
            Some(config) => config(),
            None => ConfigRevision::default(),
        }
    }

    pub fn capabilities(&self) -> Vec<String> {
        let mut capabilities: Vec<String> = BUILTIN.iter().map(|cmd| cmd.to_string()).chain(self.handlers.keys().cloned()).collect();
        capabilities.sort();

        capabilities
    }

    fn privileged(&self, cmd: &str, params: &Value) -> Option<Error> {
        if !self.options.limited || !contract::requires_privilege(cmd, params) {
            return None;
        }

        Some(
            Error::new(contract::ErrorCode::PrivilegeRequired, t!("protocol.privilege.required", cmd))
                .with_fix(t!("protocol.privilege.required.fix")),
        )
    }

    fn gate(&self, cmd: &str) -> Option<Error> {
        let config = self.config();

        (!(config.current() || allowed_while_migrating(cmd))).then(|| migration_required(config))
    }

    /// The checks every command passes before its handler, in Go's order: privilege, licence, migration, parameters.
    fn admit(&self, cmd: &str, params: &Value) -> Result<(), Error> {
        if let Some(refused) = self.privileged(cmd, params) {
            return Err(refused);
        }

        if !self.license().allows(cmd) {
            return Err(license_required());
        }

        if let Some(gated) = self.gate(cmd) {
            return Err(gated);
        }

        contract::validate(&contract::params_definition(cmd), params)
            .map_err(|error| Error::bad_request(t!("protocol.params.invalid", format!("params{error}"))))
    }

    /// pupitred dev enters here, so a terminal gets the same handlers, validation and refusals as the app.
    pub fn call(&self, cmd: &str, params: &Value, emit: Option<Sink>) -> Result<Raw, Error> {
        if !self.has(cmd) {
            return Err(errors::unknown_command(cmd));
        }

        let params = if params.is_null() { Value::Object(Default::default()) } else { params.clone() };

        self.admit(cmd, &params)?;

        let raw = String::from_utf8(gocompat::json::marshal(&params)).unwrap_or_else(|_| "{}".into());

        self.invoke(cmd, &Context::detached(emit), &raw)
    }

    fn invoke(&self, cmd: &str, ctx: &Context, raw: &str) -> Result<Raw, Error> {
        match cmd {
            "hello" => return self.hello(ctx, raw).map(|result| gocompat::json::raw(&result)),
            "ping" => return Ok(gocompat::json::raw(&self.ping())),
            _ => {}
        }

        let handler = &self.handlers[cmd];

        quietly(|| catch_unwind(AssertUnwindSafe(|| handler(ctx, raw))))
            .unwrap_or_else(|payload| Err(Error::internal(panic_text(payload.as_ref()))))
    }
}

thread_local! {
    static IN_HANDLER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn quietly<R>(body: impl FnOnce() -> R) -> R {
    let previous = IN_HANDLER.with(|flag| flag.replace(true));
    let result = body();
    IN_HANDLER.with(|flag| flag.set(previous));

    result
}

/// Go's recover prints nothing: a handler's panic becomes an internal error, not a trace on the session's stderr.
pub fn silence_handler_panics() {
    let previous = std::panic::take_hook();

    std::panic::set_hook(Box::new(move |info| {
        if !IN_HANDLER.with(std::cell::Cell::get) {
            previous(info);
        }
    }));
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        return (*text).to_string();
    }

    payload.downcast_ref::<String>().cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests;
