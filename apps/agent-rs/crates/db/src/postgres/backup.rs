use std::io;

use i18n::t;
use modules::{Context, Result};
use sha2::{Digest, Sha256};
use sys::Command;

use super::module::{DATA_HOME, DEFAULT_DATABASE, count, psql};
use crate::joined::joined;
use crate::room;
use crate::stream::{self, Reader, Writer};

const LIST_DATABASES: &str =
    "SELECT datname FROM pg_database WHERE datallowconn AND NOT datistemplate AND datname <> 'postgres' ORDER BY datname";

pub fn databases(ctx: &Context) -> Result<Vec<String>> {
    let out = psql(ctx, &["psql", "--no-psqlrc", &format!("--dbname={DEFAULT_DATABASE}"), "-tAc", LIST_DATABASES], "")?;

    Ok(out.split('\n').map(str::trim).filter(|name| !name.is_empty()).map(String::from).collect())
}

pub fn dump_to(ctx: &Context, name: &str, w: Writer) -> Result<()> {
    stream(ctx, sys::idle(&["pg_dump", "--format=custom", &format!("--dbname={name}")]), None, w)
}

pub fn dump_roles(ctx: &Context, w: Writer) -> Result<()> {
    stream(ctx, sys::idle(&["pg_dumpall", "--roles-only"]), None, w)
}

/// No ON_ERROR_STOP: a role that already exists, the module's own included, is not a failure.
pub fn restore_roles(ctx: &Context, r: Reader) -> Result<()> {
    let argv = ["psql", "--no-psqlrc", "--quiet", &format!("--dbname={DEFAULT_DATABASE}")].map(String::from).to_vec();

    stream(ctx, argv, Some(r), Box::new(io::sink()))
}

/// The live database is renamed aside until pg_restore succeeds, so the disk must hold both: it is weighed first.
pub fn restore_from(ctx: &Context, name: &str, size: i64, r: Reader) -> Result<()> {
    room::check(ctx, name, DATA_HOME, size, 0)?;

    let aside = aside_name(name);
    if exists(ctx, &aside) {
        return Err(t!("backup.postgres.aside", name, aside.as_str(), name).into());
    }

    let held = exists(ctx, name);
    if held && let Err(error) = rename(ctx, name, &aside, false) {
        return Err(joined(error, reopen(ctx, name)));
    }

    let restore = sys::idle(&["pg_restore", "--create", "--no-password", &format!("--dbname={DEFAULT_DATABASE}")]);
    if let Err(error) = stream(ctx, restore, Some(r), Box::new(io::sink())) {
        if held {
            return Err(joined(error, put_back(ctx, name, &aside)));
        }

        return Err(error);
    }

    if held && let Err(error) = psql(ctx, &["dropdb", "--if-exists", "--force", &aside], "") {
        ctx.log(&format!("{name} restored, the copy of before left as {aside}: {error}"));
    }

    Ok(())
}

/// Hashed so every database gets its own name within the 63 bytes Postgres keeps of one.
pub(super) fn aside_name(name: &str) -> String {
    let digest = Sha256::digest(name.as_bytes());
    let hex: String = digest[..8].iter().map(|byte| format!("{byte:02x}")).collect();

    format!("pupitre_aside_{hex}")
}

fn exists(ctx: &Context, name: &str) -> bool {
    count(ctx, DEFAULT_DATABASE, &format!("SELECT 1 FROM pg_database WHERE datname = '{name}'")) == "1"
}

fn rename(ctx: &Context, from: &str, to: &str, allow: bool) -> Result<()> {
    let script = [
        format!(r#"ALTER DATABASE "{from}" ALLOW_CONNECTIONS false;"#),
        format!("SELECT pg_terminate_backend(pid, 10000) FROM pg_stat_activity WHERE datname = '{from}' AND pid <> pg_backend_pid();"),
        format!(r#"ALTER DATABASE "{from}" RENAME TO "{to}";"#),
        format!(r#"ALTER DATABASE "{to}" ALLOW_CONNECTIONS {allow};"#),
        String::new(),
    ]
    .join("\n");

    psql(ctx, &["psql", "--no-psqlrc", "--quiet", "-v", "ON_ERROR_STOP=1", &format!("--dbname={DEFAULT_DATABASE}")], &script)?;

    Ok(())
}

fn reopen(ctx: &Context, name: &str) -> Result<()> {
    let statement = format!(r#"ALTER DATABASE "{name}" ALLOW_CONNECTIONS true"#);
    psql(ctx, &["psql", "--no-psqlrc", "--quiet", &format!("--dbname={DEFAULT_DATABASE}"), "-c", &statement], "")?;

    Ok(())
}

fn put_back(ctx: &Context, name: &str, aside: &str) -> Result<()> {
    psql(ctx, &["dropdb", "--if-exists", "--force", name], "")?;

    rename(ctx, aside, name, true)
}

fn stream(ctx: &Context, argv: Vec<String>, input: Option<Reader>, output: Writer) -> Result<()> {
    sys::exec(
        ctx,
        Command {
            user: "postgres".into(),
            dir: DATA_HOME.into(),
            argv,
            input,
            output: Some(output),
            timeout: Some(stream::TIMEOUT),
            ..Command::default()
        },
    )?;

    Ok(())
}
