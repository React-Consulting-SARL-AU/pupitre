use std::collections::BTreeMap;

use modules::{Context, Result};
use sys::Command;

use super::backup::databases;
use super::module::{DATA_HOME, DEFAULT_DATABASE, psql, require_installed};
use crate::databases::{Database, Dropper, FIGURES_TIMEOUT, sorted};

const COUNTED_PREFIX: &str = "pupitre-tables ";

const LIST_SIZES: &str = "SELECT pg_database_size(oid), datname FROM pg_database WHERE datallowconn AND NOT datistemplate";

pub const DROPPER: Dropper = Dropper { names, system: &["postgres", "template0", "template1"], drop: drop_database };

pub fn list(ctx: &Context) -> Result<Vec<Database>> {
    let names = names(ctx)?;

    let sizes = sizes(ctx);
    let counts = table_counts(ctx, &names);

    let listed = names
        .into_iter()
        .enumerate()
        .map(|(rank, name)| Database { size_bytes: sizes.get(&name).copied(), tables: counts.get(&rank).copied(), name })
        .collect();

    Ok(sorted(listed))
}

fn names(ctx: &Context) -> Result<Vec<String>> {
    require_installed(ctx)?;

    databases(ctx)
}

fn sizes(ctx: &Context) -> BTreeMap<String, i64> {
    let out = figured(ctx, &["psql", "--no-psqlrc", &format!("--dbname={DEFAULT_DATABASE}"), "-tAc", LIST_SIZES], String::new());

    out.split('\n')
        .filter_map(|line| line.split_once('|'))
        .filter_map(|(size, name)| Some((name.to_string(), size.parse().ok()?)))
        .collect()
}

/// PostgreSQL counts a database's tables only from inside it: one psql visits them all, and one that refuses is passed over.
fn table_counts(ctx: &Context, names: &[String]) -> BTreeMap<usize, i64> {
    let script: String = names
        .iter()
        .enumerate()
        .map(|(rank, name)| {
            format!(
                "\\connect {}\nSELECT '{COUNTED_PREFIX}{rank} ' || count(*) FROM pg_catalog.pg_tables \
WHERE schemaname NOT IN ('pg_catalog', 'information_schema');\n",
                conninfo(name)
            )
        })
        .collect();

    if script.is_empty() {
        return BTreeMap::new();
    }

    let out = figured(ctx, &["psql", "--no-psqlrc", "--quiet", "-tA", &format!("--dbname={DEFAULT_DATABASE}")], script);

    out.split('\n')
        .filter_map(|line| line.trim().strip_prefix(COUNTED_PREFIX)?.split_once(' '))
        .filter_map(|(rank, count)| Some((rank.parse().ok()?, count.parse().ok()?)))
        .collect()
}

/// A connection string rather than a bare name, which psql reads as one when it holds an equals sign.
fn conninfo(name: &str) -> String {
    let value = name.replace('\\', "\\\\").replace('\'', "\\'");

    format!("\"dbname='{}'\"", value.replace('"', "\"\""))
}

fn figured(ctx: &Context, argv: &[&str], stdin: String) -> String {
    let answer = sys::exec(
        ctx,
        Command {
            user: "postgres".into(),
            dir: DATA_HOME.into(),
            stdin: stdin.into_bytes(),
            timeout: Some(FIGURES_TIMEOUT),
            ..Command::new(argv)
        },
    );

    match answer {
        Ok(out) => out.stdout,
        Err(error) => error.output().map(|out| out.stdout.clone()).unwrap_or_default(),
    }
}

/// FORCE closes the sessions still open on it, which would otherwise have the drop refused.
fn drop_database(ctx: &Context, name: &str) -> Result<()> {
    let statement = format!("DROP DATABASE \"{}\" WITH (FORCE);\n", name.replace('"', "\"\""));

    psql(ctx, &["psql", "--no-psqlrc", "--quiet", "-v", "ON_ERROR_STOP=1", &format!("--dbname={DEFAULT_DATABASE}")], &statement)?;

    Ok(())
}
