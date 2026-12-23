use std::collections::BTreeMap;

use gocompat::fmt::quote;
use i18n::t;
use modules::{Context, Result};

use super::backup::{LISTED_PREFIX, SYSTEM_DATABASES, databases, script};
use super::module::require_installed;
use crate::databases::{Database, Dropper, figures, weighed};

const DROPPED: &str = "pupitre-dropped";

/// One script for the names and their figures: mongosh alone takes a second to start.
const LIST: &str = r#"admin.adminCommand({ listDatabases: 1 }).databases.forEach((entry) => { let held = -1; try { held = db.getSiblingDB(entry.name).getCollectionInfos({}, { nameOnly: true }).filter((one) => one.type !== "view" && !one.name.startsWith("system.")).length; } catch (error) {} print("pupitre-db " + Number(entry.sizeOnDisk) + " " + held + " " + entry.name); });"#;

pub const DROPPER: Dropper = Dropper { names, system: &SYSTEM_DATABASES, drop: drop_database };

pub fn list(ctx: &Context) -> Result<Vec<Database>> {
    require_installed(ctx)?;

    let out = script(ctx, LIST)?;
    let read: BTreeMap<String, (i64, i64)> = out
        .split('\n')
        .filter_map(|line| figures(line.trim().strip_prefix(LISTED_PREFIX)?, ' '))
        .filter(|(name, _)| !SYSTEM_DATABASES.contains(&name.as_str()))
        .collect();

    let mut listed = weighed(read.keys().cloned().collect(), Some(read));
    for database in &mut listed {
        database.tables = database.tables.filter(|count| *count >= 0);
    }

    Ok(listed)
}

fn names(ctx: &Context) -> Result<Vec<String>> {
    require_installed(ctx)?;

    databases(ctx)
}

fn drop_database(ctx: &Context, name: &str) -> Result<()> {
    let out = script(ctx, &format!(r#"if (admin.getSiblingDB({}).dropDatabase().ok === 1) print("{DROPPED}");"#, quote(name)))?;

    if !out.contains(DROPPED) {
        let said = out.lines().find(|line| line.contains("Error")).unwrap_or_default().trim();

        return Err(t!("db.mongodb.drop.refused", name, said).into());
    }

    Ok(())
}
