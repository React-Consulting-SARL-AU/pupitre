//! The databases of the demo's engines, kept in the run's state folder so a deleted one stays deleted.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::files::home;
use super::{Answer, Demo, Refused};
use crate::demo::events::pause;
use crate::views::services::exportable;

const EXPORT_MS: u64 = 1200;
const GESTURE_MS: u64 = 500;
const DUMPS: &str = "dumps";

#[derive(Clone, Serialize, Deserialize)]
struct Database {
    name: String,
    size_bytes: u64,
    tables: u64,
}

const HELD: [(&str, u64, u64); 6] = [
    ("flyleaf", 48_234_496, 31),
    ("flyleaf_test", 9_437_184, 31),
    ("intranet", 126_877_696, 58),
    ("invoices-2025", 21_811_200, 14),
    ("notes", 7_864_320, 0),
    ("old shop", 13_002_342, 22),
];

fn trace(demo: &Demo, engine: &str) -> PathBuf {
    demo.state
        .join(demo.server)
        .join(format!("databases__{engine}.json"))
}

fn listed(demo: &Demo, engine: &str) -> Vec<Database> {
    fs::read_to_string(trace(demo, engine))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| {
            HELD.map(|(name, size_bytes, tables)| Database {
                name: name.to_owned(),
                size_bytes,
                tables,
            })
            .to_vec()
        })
}

fn keep(demo: &Demo, engine: &str, mut databases: Vec<Database>) {
    databases.sort_by(|a, b| a.name.cmp(&b.name));

    let _ = fs::create_dir_all(demo.state.join(demo.server));
    let _ = fs::write(trace(demo, engine), json!(databases).to_string());
}

fn refused(message: String, fix: &str) -> Answer {
    Err(Refused {
        code: "bad_request",
        message,
        fix: Some(fix.to_owned()),
    })
}

fn dump(demo: &Demo, engine: &str, name: &str) -> Answer {
    if !exportable(name) {
        return refused(
            format!("database name refused: {name}"),
            "A database name is letters, digits, dashes and underscores, 64 characters at most.",
        );
    }

    pause(demo.events, EXPORT_MS);

    let suffix = match engine {
        "postgres" => "dump",
        "mongodb" => "archive.gz",
        _ => "sql",
    };
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M");
    let file = format!("{DUMPS}/{name}_{stamp}.{suffix}");
    let text = format!("-- {name} dump\n");
    let folder = home(demo);

    let _ = fs::create_dir_all(folder.join(DUMPS));
    let _ = fs::write(folder.join(&file), &text);

    Ok(json!({ "path": format!("/home/dev/{file}"), "size_bytes": text.len() }))
}

fn drop_one(demo: &Demo, engine: &str, name: &str) -> Answer {
    let mut databases = listed(demo, engine);
    let before = databases.len();

    pause(demo.events, GESTURE_MS);
    databases.retain(|database| database.name != name);

    if databases.len() == before {
        return refused(
            format!("no database {name} on this engine"),
            "Read the list again: it may have been deleted since.",
        );
    }

    keep(demo, engine, databases);

    Ok(json!({ "dropped": name }))
}

fn import(demo: &Demo, engine: &str, params: &Value) -> Answer {
    let Some(name) = params["into"].as_str().or(params["name"].as_str()) else {
        return Ok(json!({ "imported": [] }));
    };
    let mut databases = listed(demo, engine);

    pause(demo.events, GESTURE_MS);

    if databases.iter().all(|database| database.name != name) {
        databases.push(Database {
            name: name.to_owned(),
            size_bytes: 8_388_608,
            tables: 12,
        });
        keep(demo, engine, databases);
    }

    Ok(json!({ "imported": [name] }))
}

fn shell(engine: &str, name: &str) -> Answer {
    let client = match engine {
        "postgres" => "psql",
        "mongodb" => "mongosh",
        _ => "mysql",
    };

    Ok(json!({ "command": format!("{client} {name}").trim_end() }))
}

pub fn answer(demo: &Demo, cmd: &str, params: &Value) -> Option<Answer> {
    let engine = params["engine"].as_str().unwrap_or_default();
    let name = params["name"].as_str().unwrap_or_default();

    match cmd {
        "db.list" => Some(Ok(json!({ "databases": listed(demo, engine) }))),
        "db.drop" => Some(drop_one(demo, engine, name)),
        "db.dump" => Some(dump(demo, engine, name)),
        "db.import" => Some(import(demo, engine, params)),
        "db.shell" => Some(shell(engine, name)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::agent::recording;
    use crate::demo::events::Kept;

    #[test]
    fn a_deleted_database_leaves_the_list_and_its_export_brings_it_back() {
        let state = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let held = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let kept = Kept::default();
        let demo = Demo {
            server: "demo-atelier",
            recording: &held,
            state: state.path(),
            events: &kept,
        };
        let ask = |cmd: &str, params: Value| match answer(&demo, cmd, &params) {
            Some(Ok(answer)) => answer,
            Some(Err(refused)) => json!({ "refused": refused.message }),
            None => panic!("{cmd} not answered"),
        };
        let names = || {
            ask("db.list", json!({ "engine": "postgres" }))["databases"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|database| database["name"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let one = json!({ "engine": "postgres", "name": "flyleaf" });
        let path = ask("db.dump", one.clone())["path"].clone();

        assert!(path.as_str().is_some_and(|path| path.ends_with(".dump")));
        assert_eq!(ask("db.drop", one.clone())["dropped"], "flyleaf");
        assert!(!names().contains(&"flyleaf".to_owned()));
        assert!(ask("db.drop", one)["refused"].is_string());

        ask(
            "db.import",
            json!({ "engine": "postgres", "name": "flyleaf_20260101-1200.dump", "into": "flyleaf" }),
        );

        assert_eq!(names()[0], "flyleaf");
    }
}
