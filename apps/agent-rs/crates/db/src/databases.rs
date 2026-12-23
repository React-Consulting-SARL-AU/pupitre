use std::collections::BTreeMap;
use std::time::Duration;

use modules::{Context, Result};
use serde::Serialize;

/// Past it the engine's own figures are left out, and the names are answered alone.
pub const FIGURES_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Database {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tables: Option<i64>,
}

/// One database's worth of `<number> <number> <name>`, the name last since it may hold anything.
pub fn figures(line: &str, separator: char) -> Option<(String, (i64, i64))> {
    let mut parts = line.splitn(3, separator);
    let (first, second, name) = (parts.next()?, parts.next()?, parts.next()?);

    Some((name.to_string(), (first.trim().parse().ok()?, second.trim().parse().ok()?)))
}

/// A database the figures do not name holds nothing, unless they could not be read at all.
pub fn weighed(names: Vec<String>, figures: Option<BTreeMap<String, (i64, i64)>>) -> Vec<Database> {
    let listed = names
        .into_iter()
        .map(|name| {
            let held = figures.as_ref().map(|figures| figures.get(&name).copied().unwrap_or_default());

            Database { size_bytes: held.map(|(size, _)| size), tables: held.map(|(_, tables)| tables), name }
        })
        .collect();

    sorted(listed)
}

pub fn sorted(mut listed: Vec<Database>) -> Vec<Database> {
    listed.sort_by(|a, b| a.name.cmp(&b.name));

    listed
}

/// What the engine keeps for itself is told apart from what does not exist, so the refusal says which.
pub struct Dropper {
    pub names: fn(&Context) -> Result<Vec<String>>,
    pub system: &'static [&'static str],
    pub drop: fn(&Context, &str) -> Result<()>,
}
