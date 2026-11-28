use std::sync::Arc;

use contract::ErrorCode;
use i18n::t;
use modules::{Context, Engine, Result, emitter, refusal};
use protocol::Server;
use serde::{Deserialize, Serialize};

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
struct QueryParams {
    #[serde(flatten)]
    target: Target,
    #[serde(default)]
    query: String,
}

struct DbEngine {
    id: &'static str,
    dump: fn(&Context, &str) -> Result<(String, i64)>,
    load: fn(&Context, &str) -> Result<Vec<String>>,
    shell: fn(&Context, &str) -> Result<String>,
    url: fn(&Context, &str) -> Result<String>,
}

type Querier = fn(&Context, &str, &str) -> Result<QueryResult>;

fn engine_of(name: &str) -> Option<DbEngine> {
    match name {
        "mysql" => Some(DbEngine { id: mysql::ID, dump: mysql::dump, load: mysql::import, shell: mysql::shell, url: mysql::url }),
        "postgres" => {
            Some(DbEngine { id: postgres::ID, dump: postgres::dump, load: postgres::import, shell: postgres::shell, url: postgres::url })
        }
        "mongodb" => {
            Some(DbEngine { id: mongodb::ID, dump: mongodb::dump, load: mongodb::import, shell: mongodb::shell, url: mongodb::url })
        }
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
        command(&runner, ctx, raw, |chosen, mctx, name| Ok(ImportResult { imported: (chosen.load)(mctx, name)? }))
    });

    let runner = engine.clone();
    server.register("db.shell", move |ctx, raw| {
        command(&runner, ctx, raw, |chosen, mctx, name| Ok(ShellResult { command: (chosen.shell)(mctx, name)? }))
    });

    let runner = engine.clone();
    server.register("db.url", move |ctx, raw| {
        command(&runner, ctx, raw, |chosen, mctx, name| Ok(UrlResult { url: (chosen.url)(mctx, name)? }))
    });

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
        let Some(chosen) = engine_of(&self.engine) else {
            return Err(protocol::Error::bad_request(t!("db.engine.unknown", self.engine.as_str())).with_fix(t!("db.engine.unknown.fix")));
        };

        self.check_name()?;

        Ok(chosen)
    }

    /// The name reaches an identifier, a path under ~/dumps and an argv as it is.
    fn check_name(&self) -> std::result::Result<(), protocol::Error> {
        if !self.name.is_empty() && !dumps::safe_name(&self.name) {
            return Err(protocol::Error::bad_request(t!("db.name.invalid", self.name.as_str())).with_fix(t!("db.name.invalid.fix")));
        }

        Ok(())
    }
}
