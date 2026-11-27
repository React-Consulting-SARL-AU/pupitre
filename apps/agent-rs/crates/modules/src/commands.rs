use std::sync::Arc;

use contract::{ErrorCode, StepEvent};
use i18n::t;
use protocol::{Fields, Server};
use serde::Deserialize;
use sys::{Command, Output, describe};

use crate::engine::{Config, Secrets, Sink, nullable};
use crate::{Engine, Error, Request};

#[derive(Deserialize)]
struct InstallParams {
    #[serde(default, deserialize_with = "nullable")]
    modules: Vec<String>,
    #[serde(default, deserialize_with = "nullable")]
    config: Config,
    #[serde(default, deserialize_with = "nullable")]
    defer: Vec<String>,
    #[serde(default)]
    secrets_stdin: bool,
}

#[derive(Deserialize)]
struct ModulesParams {
    #[serde(default, deserialize_with = "nullable")]
    modules: Vec<String>,
}

#[derive(Deserialize)]
struct ConfigParams {
    #[serde(default)]
    id: String,
}

pub fn register_commands(server: &mut Server, engine: Arc<Engine>) {
    let shared = engine.clone();
    server.register("catalog", move |_, _| Ok(shared.catalog()));

    let shared = engine.clone();
    server.register("install", move |ctx, raw| {
        let params: InstallParams = params(raw)?;
        let secrets = decode_secrets(ctx.secrets.as_deref(), params.secrets_stdin)?;
        let request = Request { modules: params.modules, config: untyped(params.config), defer: params.defer, secrets, persist: true };

        shared.install(request, emitter(ctx)).map_err(refusal)
    });

    let shared = engine.clone();
    server.register("install.check", move |ctx, raw| {
        let params: InstallParams = params(raw)?;
        let request = Request { modules: params.modules, config: untyped(params.config), defer: params.defer, ..Request::default() };

        shared.check(request, emitter(ctx)).map_err(refusal)
    });

    let shared = engine.clone();
    server.register("uninstall", move |ctx, raw| {
        let params: ModulesParams = params(raw)?;

        shared.uninstall(&params.modules, emitter(ctx)).map_err(refusal)
    });

    let shared = engine.clone();
    server.register("upgrade", move |ctx, raw| {
        let params: ModulesParams = params(raw)?;

        shared.upgrade(Request { modules: params.modules, ..Request::default() }, emitter(ctx)).map_err(refusal)
    });

    let shared = engine.clone();
    server.register("module.config", move |_, raw| {
        let params: ConfigParams = params(raw)?;

        shared.config(&params.id).map_err(refusal)
    });

    server.register("report", move |_, _| engine.report().map_err(refusal));
}

fn params<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, protocol::Error> {
    gocompat::json::unmarshal(raw.as_bytes())
        .map_err(|error| protocol::Error::bad_request(t!("command.params.unreadable", error.to_string())))
}

/// Go decodes params into `any`: every number the app sent is a float64 from here on.
fn untyped(config: Config) -> Config {
    config
        .into_iter()
        .map(|(id, values)| (id, values.into_iter().map(|(key, value)| (key, gocompat::json::as_any(value))).collect()))
        .collect()
}

/// A refusal reaches the app as it was worded; any other failure is an internal error carrying its text.
pub fn refusal(error: Error) -> protocol::Error {
    match error.downcast::<protocol::Error>() {
        Ok(refused) => *refused,
        Err(other) => protocol::Error::internal(other),
    }
}

fn decode_secrets(raw: Option<&str>, expected: bool) -> Result<Secrets, protocol::Error> {
    let raw = raw.unwrap_or_default();
    if !expected || raw.is_empty() {
        return Ok(Secrets::new());
    }

    let checked = contract::decode(raw.as_bytes())
        .map_err(|error| error.to_string())
        .and_then(|value| contract::validate("InstallSecrets", &value).map_err(|error| error.to_string()));

    if let Err(reason) = checked {
        return Err(protocol::Error::bad_request(t!("secrets.invalid", reason)).with_fix(t!("secrets.install.fix")));
    }

    gocompat::json::unmarshal(raw.as_bytes())
        .map_err(|error| protocol::Error::new(ErrorCode::Internal, t!("secrets.unreadable", error.to_string())))
}

pub fn emitter(ctx: &protocol::Context) -> Option<Sink> {
    let sink = ctx.sink()?;

    Some(Arc::new(move |event: StepEvent| {
        let mut fields =
            Fields::new().with("module", &event.module).with("step", &event.step).with("status", &event.status).with("ms", &event.ms);

        if !event.replay.is_empty() {
            fields = fields.with("replay", &event.replay);
        }

        if !event.message.is_empty() {
            fields = fields.with("message", &event.message);
        }

        sink("step", fields);
    }))
}

/// Journals only the size and exit, never the body: a release index, an install script, an account's details.
pub fn quiet(ctx: &dyn sys::Context, cmd: Command) -> sys::Result<Output> {
    ctx.log(&format!("$ {}", describe(&cmd)));

    let result = ctx.sys().run(cmd);
    let out = match &result {
        Ok(out) => out.clone(),
        Err(error) => error.output().cloned().unwrap_or_default(),
    };

    ctx.log(&format!("  {} byte(s) out, {} byte(s) err, exit {}", out.stdout.len(), out.stderr.len(), out.code));

    result
}
