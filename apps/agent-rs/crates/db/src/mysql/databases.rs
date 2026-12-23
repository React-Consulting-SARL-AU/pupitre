use i18n::t;
use modules::{Context, Result};
use sys::Command;

use super::backup::{SYSTEM_DATABASES, ask, databases};
use super::module::{MYSQL_ENGINE, engine_of, quote, require_installed};
use crate::databases::{Database, Dropper, FIGURES_TIMEOUT, figures, weighed};

/// A transaction that names its tables without having picked the database outlives the KILLs below.
const LOCK_WAIT_S: u32 = 15;

const LOCK_WAIT_EXCEEDED: &str = "ERROR 1205";

pub const DROPPER: Dropper = Dropper { names, system: &SYSTEM_DATABASES, drop: drop_database };

pub fn list(ctx: &Context) -> Result<Vec<Database>> {
    let names = names(ctx)?;

    let statement = format!(
        "{}SELECT COALESCE(SUM(data_length + index_length), 0), SUM(table_type = 'BASE TABLE'), table_schema \
FROM information_schema.tables GROUP BY table_schema",
        fresh_figures(ctx)
    );
    let answer = sys::exec(
        ctx,
        Command {
            timeout: Some(FIGURES_TIMEOUT),
            ..Command::new(&["mysql", "--protocol=socket", "--default-character-set=utf8mb4", "-N", "-B", "--raw", "-e", &statement])
        },
    );

    let read = answer.ok().map(|out| out.stdout.split('\n').filter_map(|line| figures(line, '\t')).collect());

    Ok(weighed(names, read))
}

fn names(ctx: &Context) -> Result<Vec<String>> {
    require_installed(ctx)?;

    databases(ctx)
}

fn drop_database(ctx: &Context, name: &str) -> Result<()> {
    let sessions =
        ask(ctx, &format!("SELECT id FROM information_schema.processlist WHERE db = '{}' AND id <> CONNECTION_ID()", quote(name)))?;
    let kills: Vec<String> = sessions.iter().filter_map(|id| id.trim().parse::<u64>().ok()).map(|id| format!("KILL {id};")).collect();

    if !kills.is_empty() {
        // A session may end on its own between the two, which --force steps over.
        let _ = sys::exec(ctx, Command::new(&["mysql", "--protocol=socket", "--force", "-e", &kills.join(" ")]));
    }

    let statement = format!("SET SESSION lock_wait_timeout = {LOCK_WAIT_S}; DROP DATABASE `{}`;", name.replace('`', "``"));
    let Err(error) = sys::exec(ctx, Command::new(&["mysql", "--protocol=socket", "--default-character-set=utf8mb4", "-e", &statement]))
    else {
        return Ok(());
    };

    if error.to_string().contains(LOCK_WAIT_EXCEEDED) {
        return Err(protocol::Error::bad_request(t!("db.mysql.drop.held", name)).with_fix(t!("db.mysql.drop.held.fix")).into());
    }

    Err(error.into())
}

/// MySQL 8 answers sizes up to a day old unless told otherwise; MariaDB has no such variable.
fn fresh_figures(ctx: &Context) -> &'static str {
    if engine_of(ctx) == MYSQL_ENGINE { "SET SESSION information_schema_stats_expiry = 0; " } else { "" }
}
