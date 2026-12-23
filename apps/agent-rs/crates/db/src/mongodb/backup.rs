use std::io;

use gocompat::fmt::quote;
use i18n::t;
use modules::{Context, Result};
use sys::Command;

use super::module::{AUTH_DATABASE, LOOPBACK, app_user, last_line, port, with_credentials};
use crate::room;
use crate::stream::{Reader, TIMEOUT as STREAM_TIMEOUT, Writer};

pub(super) const LISTED_PREFIX: &str = "pupitre-db ";
const WEIGHED_PREFIX: &str = "pupitre-bytes ";
const SCRIPT_DONE: &str = "pupitre-script-done";
const DATA_DIR: &str = "/var/lib/mongodb";

pub(super) const SYSTEM_DATABASES: [&str; 3] = ["admin", "config", "local"];

pub fn databases(ctx: &Context) -> Result<Vec<String>> {
    let out = script(
        ctx,
        &format!(
            r#"admin.adminCommand({{ listDatabases: 1, nameOnly: true }}).databases.forEach((entry) => print("{LISTED_PREFIX}" + entry.name));"#
        ),
    )?;

    Ok(out
        .split('\n')
        .filter_map(|line| line.trim().strip_prefix(LISTED_PREFIX))
        .filter(|name| !SYSTEM_DATABASES.contains(name))
        .map(String::from)
        .collect())
}

pub fn dump_to(ctx: &Context, name: &str, w: Writer) -> Result<()> {
    with_credentials(ctx, |credentials| {
        let argv = sys::idle(&[vec!["mongodump".to_string()], credentials, vec![format!("--db={name}"), "--archive".into()]].concat());
        sys::exec(ctx, Command { argv, output: Some(w), timeout: Some(STREAM_TIMEOUT), ..Command::default() })?;

        Ok(())
    })
}

/// MongoDB renames no database, so instead of a swap the disk is weighed against what the drop gives back.
pub fn restore_from(ctx: &Context, name: &str, size: i64, r: Reader) -> Result<()> {
    let held = weight(ctx, name)?;

    room::check(ctx, name, DATA_DIR, size, held)?;

    script(ctx, &format!("admin.getSiblingDB({}).dropDatabase();", quote(name)))?;

    with_credentials(ctx, |credentials| {
        let argv = sys::idle(
            &[vec!["mongorestore".to_string()], credentials, vec!["--archive".into(), "--drop".into(), format!("--nsInclude={name}.*")]]
                .concat(),
        );
        let output: Writer = Box::new(io::sink());
        sys::exec(ctx, Command { argv, input: Some(r), output: Some(output), timeout: Some(STREAM_TIMEOUT), ..Command::default() })?;

        Ok(())
    })
}

fn weight(ctx: &Context, name: &str) -> Result<i64> {
    let out = script(
        ctx,
        &format!(
            r#"const held = admin.getSiblingDB({}).stats(); print("{WEIGHED_PREFIX}" + Math.trunc(Number(held.storageSize) + Number(held.indexSize)));"#,
            quote(name)
        ),
    )?;

    let weighed = out.split('\n').find_map(|line| line.trim().strip_prefix(WEIGHED_PREFIX).map(|value| value.parse().unwrap_or_default()));

    Ok(weighed.unwrap_or_default())
}

/// mongosh exits 0 on an uncaught error: only the script's closing word proves it ran through.
pub(super) fn script(ctx: &Context, body: &str) -> Result<String> {
    let lines = [
        format!(r#"const admin = db.getSiblingDB("{AUTH_DATABASE}");"#),
        format!(r#"admin.auth("{}", {});"#, app_user(ctx), quote(&ctx.secret("app_password"))),
        body.to_string(),
        format!(r#"print("{SCRIPT_DONE}");"#),
        String::new(),
    ]
    .join("\n");

    let argv = ["mongosh", "--quiet", "--host", LOOPBACK, "--port", &port(ctx).to_string()].map(String::from).to_vec();
    let out = sys::exec(ctx, Command { argv, stdin: lines.into_bytes(), ..Command::default() })?;

    if !out.stdout.contains(SCRIPT_DONE) {
        return Err(t!("backup.mongodb.refused", last_line(&out.stdout)).into());
    }

    Ok(out.stdout)
}
