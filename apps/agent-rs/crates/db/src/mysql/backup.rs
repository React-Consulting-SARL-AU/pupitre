use std::io;

use modules::{Context, Result};
use sys::Command;

use super::module::{MARIADB_ENGINE, app_account, quote, remote_account};
use crate::room;
use crate::stream::{Reader, TIMEOUT as STREAM_TIMEOUT, Writer};

const DATA_DIR: &str = "/var/lib/mysql";

pub(super) const SYSTEM_DATABASES: [&str; 4] = ["mysql", "sys", "information_schema", "performance_schema"];

const SYSTEM_ACCOUNTS: [&str; 8] =
    ["root", "mysql.sys", "mysql.session", "mysql.infoschema", "mariadb.sys", "debian-sys-maint", "PUBLIC", ""];

pub fn databases(ctx: &Context) -> Result<Vec<String>> {
    let out = sys::exec(
        ctx,
        Command::new(&["mysql", "--protocol=socket", "--default-character-set=utf8mb4", "-N", "-B", "-e", "SHOW DATABASES"]),
    )?;

    Ok(out
        .stdout
        .split('\n')
        .map(str::trim)
        .filter(|name| !name.is_empty() && !SYSTEM_DATABASES.contains(name))
        .map(String::from)
        .collect())
}

pub fn dump_to(ctx: &Context, name: &str, w: Writer) -> Result<()> {
    let argv = sys::idle(&[
        "mysqldump",
        "--protocol=socket",
        "--single-transaction",
        "--routines",
        "--triggers",
        "--events",
        "--default-character-set=utf8mb4",
        "--databases",
        name,
    ]);

    sys::exec(ctx, Command { argv, output: Some(w), timeout: Some(STREAM_TIMEOUT), ..Command::default() })?;

    Ok(())
}

/// A dump names its database inside its SQL, so it cannot load aside and swap in: the disk is weighed before the drop.
pub fn restore_from(ctx: &Context, name: &str, size: i64, r: Reader) -> Result<()> {
    let held = weight(ctx, name)?;

    room::check(ctx, name, DATA_DIR, size, held)?;

    sys::exec(ctx, Command::new(&["mysql", "--protocol=socket", "-e", &format!("DROP DATABASE IF EXISTS `{name}`")]))?;

    replay(ctx, sys::idle(&["mysql", "--protocol=socket", "--default-character-set=utf8mb4"]), r)
}

fn weight(ctx: &Context, name: &str) -> Result<i64> {
    let statement = format!(
        "SELECT COALESCE(SUM(data_length + index_length), 0) FROM information_schema.tables WHERE table_schema = '{}'",
        quote(name)
    );
    let lines = ask(ctx, &statement)?;

    Ok(lines.first().and_then(|line| line.trim().parse().ok()).unwrap_or_default())
}

/// Grants come after every CREATE USER, since a grant may name a role another line creates.
pub fn dump_users(ctx: &Context, mut w: Writer) -> Result<()> {
    let mut made = Vec::new();
    let mut granted = Vec::new();

    for account in hand_made_accounts(ctx)? {
        let lines = ask(ctx, &format!("{}SHOW CREATE USER {account}; SHOW GRANTS FOR {account}", digests_as_hex(ctx)))?;
        let Some((created, grants)) = lines.split_first() else {
            continue;
        };

        made.extend([format!("DROP USER IF EXISTS {account}"), created.clone()]);
        granted.extend_from_slice(grants);
    }

    made.extend(granted);
    made.push("FLUSH PRIVILEGES".to_string());

    w.write_all(format!("{};\n", made.join(";\n")).as_bytes())?;

    Ok(())
}

/// Replayed before the databases, so a view's definer exists when the view is created.
pub fn restore_users(ctx: &Context, r: Reader) -> Result<()> {
    replay(ctx, ["mysql", "--protocol=socket", "--default-character-set=utf8mb4"].map(String::from).to_vec(), r)
}

fn replay(ctx: &Context, argv: Vec<String>, r: Reader) -> Result<()> {
    sys::exec(
        ctx,
        Command { argv, input: Some(r), output: Some(Box::new(io::sink())), timeout: Some(STREAM_TIMEOUT), ..Command::default() },
    )?;

    Ok(())
}

fn hand_made_accounts(ctx: &Context) -> Result<Vec<String>> {
    let modules_own = [app_account(ctx), remote_account(ctx)];
    let quoted: Vec<String> =
        SYSTEM_ACCOUNTS.iter().map(|name| name.to_string()).chain(modules_own).map(|name| format!("'{}'", quote(&name))).collect();

    ask(
        ctx,
        &format!(
            "SELECT CONCAT(QUOTE(User), '@', QUOTE(Host)) FROM mysql.user WHERE User NOT IN ({}) ORDER BY User, Host",
            quoted.join(", ")
        ),
    )
}

/// MySQL 8 caching_sha2 digests are raw bytes that only survive a text file in hex; MariaDB's are text already.
fn digests_as_hex(ctx: &Context) -> &'static str {
    if ctx.string("engine") == MARIADB_ENGINE {
        return "";
    }

    "SET SESSION print_identified_with_as_hex = ON; "
}

pub(super) fn ask(ctx: &Context, statement: &str) -> Result<Vec<String>> {
    let out = sys::exec(ctx, Command::new(&["mysql", "--protocol=socket", "-N", "-B", "--raw", "-e", statement]))?;

    Ok(out.stdout.split('\n').map(|line| line.trim_end_matches('\r')).filter(|line| !line.is_empty()).map(String::from).collect())
}
