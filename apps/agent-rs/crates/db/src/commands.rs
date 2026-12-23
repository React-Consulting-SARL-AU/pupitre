use std::sync::Arc;

use contract::ErrorCode;
use i18n::t;
use modules::{Context, Engine, Result, emitter, refusal};
use protocol::Server;
use serde::{Deserialize, Serialize};

use crate::databases::{Database, Dropper};
use crate::query::{self, QueryResult};
use crate::{dumps, mongodb, mysql, postgres, redis};

#[derive(Serialize)]
struct DumpResult {
    path: String,
    size_bytes: i64,
}

#[derive(Serialize)]
struct ImportResult {
    imported: Vec<String>,
}

#[derive(Serialize)]
struct ShellResult {
    command: String,
}

#[derive(Serialize)]
struct ListResult {
    databases: Vec<Database>,
}

#[derive(Serialize)]
struct DropResult {
    dropped: String,
}

#[derive(Serialize)]
struct UrlResult {
    url: String,
}

#[derive(Default, Deserialize)]
struct Target {
    #[serde(default)]
    engine: String,
    #[serde(default)]
    name: String,
}

#[derive(Default, Deserialize)]
struct ImportParams {
    #[serde(flatten)]
    target: Target,
    #[serde(default)]
    into: String,
}

#[derive(Default, Deserialize)]
struct QueryParams {
    #[serde(flatten)]
    target: Target,
    #[serde(default)]
    query: String,
}

struct DbEngine {
    id: &'static str,
    dump: fn(&Context, &str) -> Result<(String, i64)>,
    load: fn(&Context, &str, &str) -> Result<Vec<String>>,
    shell: fn(&Context, &str) -> Result<String>,
    url: fn(&Context, &str) -> Result<String>,
    list: fn(&Context) -> Result<Vec<Database>>,
    dropper: Dropper,
}

type Querier = fn(&Context, &str, &str) -> Result<QueryResult>;

fn engine_of(name: &str) -> Option<DbEngine> {
    match name {
        "mysql" => Some(DbEngine {
            id: mysql::ID,
            dump: mysql::dump,
            load: mysql::import,
            shell: mysql::shell,
            url: mysql::url,
            list: mysql::list,
            dropper: mysql::DROPPER,
        }),
        "postgres" => Some(DbEngine {
            id: postgres::ID,
            dump: postgres::dump,
            load: postgres::import,
            shell: postgres::shell,
            url: postgres::url,
            list: postgres::list,
            dropper: postgres::DROPPER,
        }),
        "mongodb" => Some(DbEngine {
            id: mongodb::ID,
            dump: mongodb::dump,
            load: mongodb::import,
            shell: mongodb::shell,
            url: mongodb::url,
            list: mongodb::list,
            dropper: mongodb::DROPPER,
        }),
        _ => None,
    }
}

fn querier_of(name: &str) -> Option<(&'static str, Querier)> {
    match name {
        "mysql" => Some((mysql::ID, mysql::query)),
        "postgres" => Some((postgres::ID, postgres::query)),
        "mongodb" => Some((mongodb::ID, mongodb::query)),
        "redis" => Some((redis::ID, redis::query)),
        _ => None,
    }
}

pub fn register_commands(server: &mut Server, engine: Arc<Engine>) {
    let runner = engine.clone();
    server.register("db.dump", move |ctx, raw| {
        command(&runner, ctx, raw, |chosen, mctx, name| {
            let (path, size_bytes) = (chosen.dump)(mctx, name)?;

            Ok(DumpResult { path, size_bytes })
        })
    });

    let runner = engine.clone();
    server.register("db.import", move |ctx, raw| {
        let params: ImportParams = params(raw)?;
        let chosen = if params.into.is_empty() { params.target.engine()? } else { params.target.known_engine()? };
        checked_name(&params.into)?;

        if params.target.name.is_empty() && !params.into.is_empty() {
            return Err(protocol::Error::bad_request(t!("db.import.into.alone", params.into.as_str())));
        }

        runner
            .command(chosen.id, emitter(ctx), |mctx| Ok(ImportResult { imported: (chosen.load)(mctx, &params.target.name, &params.into)? }))
            .map_err(refusal)
    });

    let runner = engine.clone();
    server.register("db.shell", move |ctx, raw| {
        command(&runner, ctx, raw, |chosen, mctx, name| Ok(ShellResult { command: (chosen.shell)(mctx, name)? }))
    });

    let runner = engine.clone();
    server.register("db.url", move |ctx, raw| {
        command(&runner, ctx, raw, |chosen, mctx, name| Ok(UrlResult { url: (chosen.url)(mctx, name)? }))
    });

    let runner = engine.clone();
    server.register("db.list", move |_, raw| list_command(&runner, raw));

    let runner = engine.clone();
    server.register("db.drop", move |ctx, raw| drop_command(&runner, ctx, raw));

    server.register("db.query", move |_, raw| query_command(&engine, raw));
}

fn command<T>(
    runner: &Engine,
    ctx: &protocol::Context,
    raw: &str,
    run: impl FnOnce(&DbEngine, &Context, &str) -> Result<T>,
) -> std::result::Result<T, protocol::Error> {
    let params: Target = params(raw)?;
    let chosen = params.engine()?;

    runner.command(chosen.id, emitter(ctx), |mctx| run(&chosen, mctx, &params.name)).map_err(refusal)
}

fn list_command(runner: &Engine, raw: &str) -> std::result::Result<ListResult, protocol::Error> {
    let chosen = params::<Target>(raw)?.engine()?;

    runner.inspect(chosen.id, |mctx| Ok(ListResult { databases: (chosen.list)(mctx)? })).map_err(refusal)
}

/// Any name the engine answers with may go, even one that could be neither exported nor typed in a shell.
fn drop_command(runner: &Engine, ctx: &protocol::Context, raw: &str) -> std::result::Result<DropResult, protocol::Error> {
    let params: Target = params(raw)?;
    let chosen = params.known_engine()?;
    let name = params.name;

    if chosen.dropper.system.contains(&name.as_str()) {
        return Err(protocol::Error::bad_request(t!("db.drop.system", name.as_str())).with_fix(t!("db.drop.system.fix")));
    }

    runner
        .command(chosen.id, emitter(ctx), |mctx| {
            if !(chosen.dropper.names)(mctx)?.contains(&name) {
                return Err(protocol::Error::bad_request(t!("db.drop.unknown", name.as_str())).with_fix(t!("db.drop.unknown.fix")).into());
            }

            (chosen.dropper.drop)(mctx, &name)?;
            mctx.log(&format!("database {} dropped", gocompat::fmt::quote(&name)));

            Ok(DropResult { dropped: name })
        })
        .map_err(refusal)
}

/// Inspect, not Command: a query changes no configuration, so it neither waits on nor blocks an installation.
fn query_command(runner: &Engine, raw: &str) -> std::result::Result<QueryResult, protocol::Error> {
    let params: QueryParams = params(raw)?;

    let Some((id, run)) = querier_of(&params.target.engine) else {
        return Err(
            protocol::Error::bad_request(t!("db.engine.unknown", params.target.engine.as_str())).with_fix(t!("db.query.engine.fix"))
        );
    };

    params.target.check_name()?;

    runner
        .inspect(id, |mctx| {
            if !mctx.bool(query::ACCESS_KEY) {
                let name = mctx.manifest().name.clone();

                return Err(protocol::Error::new(ErrorCode::AccessRefused, t!("db.query.refused", name.as_str()))
                    .with_fix(t!("db.query.refused.fix", name.as_str()))
                    .into());
            }

            run(mctx, &params.target.name, &params.query)
        })
        .map_err(refusal)
}

fn params<T: for<'de> Deserialize<'de>>(raw: &str) -> std::result::Result<T, protocol::Error> {
    gocompat::json::unmarshal(raw.as_bytes())
        .map_err(|error| protocol::Error::bad_request(t!("command.params.unreadable", error.to_string())))
}

impl Target {
    fn engine(&self) -> std::result::Result<DbEngine, protocol::Error> {
        let chosen = self.known_engine()?;

        self.check_name()?;

        Ok(chosen)
    }

    fn known_engine(&self) -> std::result::Result<DbEngine, protocol::Error> {
        engine_of(&self.engine).ok_or_else(|| {
            protocol::Error::bad_request(t!("db.engine.unknown", self.engine.as_str())).with_fix(t!("db.engine.unknown.fix"))
        })
    }

    fn check_name(&self) -> std::result::Result<(), protocol::Error> {
        checked_name(&self.name)
    }
}

/// The name reaches an identifier, a path under ~/dumps and an argv as it is.
fn checked_name(name: &str) -> std::result::Result<(), protocol::Error> {
    if !name.is_empty() && !dumps::safe_name(name) {
        return Err(protocol::Error::bad_request(t!("db.name.invalid", name)).with_fix(t!("db.name.invalid.fix")));
    }

    Ok(())
}
