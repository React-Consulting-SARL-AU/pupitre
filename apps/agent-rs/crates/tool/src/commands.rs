use std::sync::Arc;

use gocompat::json::nullable;
use i18n::t;
use modules::{Context, Engine, Result, emitter, refusal};
use protocol::Server;
use serde::Deserialize;

use crate::onepassword::{self, EnvResult};

#[derive(Deserialize)]
struct SyncParams {
    #[serde(default, deserialize_with = "nullable")]
    project: String,
    #[serde(default, deserialize_with = "nullable")]
    process: String,
}

#[derive(Deserialize)]
struct EnvParams {
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    process: String,
    #[serde(default, deserialize_with = "nullable")]
    force: bool,
}

pub fn register_commands(server: &mut Server, engine: Arc<Engine>) {
    let runner = engine.clone();
    server.register("secrets.sync", move |ctx, raw| {
        command(&runner, ctx, |mctx| {
            let params: SyncParams = decode(raw)?;

            onepassword::env(mctx, &params.project, &params.process, true)
        })
    });

    server.register("project.env", move |ctx, raw| {
        command(&engine, ctx, |mctx| {
            let params: EnvParams = decode(raw)?;

            onepassword::env(mctx, &params.name, &params.process, params.force)
        })
    });
}

fn command(
    runner: &Engine,
    ctx: &protocol::Context,
    run: impl FnOnce(&Context) -> Result<EnvResult>,
) -> std::result::Result<EnvResult, protocol::Error> {
    runner.command(onepassword::ID, emitter(ctx), run).map_err(refusal)
}

fn decode<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T> {
    gocompat::json::unmarshal(raw.as_bytes())
        .map_err(|error| protocol::Error::bad_request(t!("command.params.unreadable", error.to_string())).into())
}
