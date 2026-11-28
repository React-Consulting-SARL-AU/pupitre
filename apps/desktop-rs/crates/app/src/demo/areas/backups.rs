//! The demo's backups: the atelier backs up every day to its bucket and can go back to a backup; the laboratory has
//! no bucket until the setup turns `core.backup` on. Each run, restore and uninstall streams its steps.

use std::path::PathBuf;

use serde_json::{Map, Value, json};

use super::catalog::installed;
use super::{Answer, Demo, Refused};
use crate::demo::events::steps;
use crate::demo::now_ms;
use crate::views::catalog::DEMO_CATALOG;

/// Configured from the start; any other server once the setup installed `core.backup`.
const CONFIGURED: &str = "demo-atelier";

const BACKUP_MODULE: &str = "core.backup";

const MANIFEST: &str = include_str!("../../../demo/backups/manifest.json");
const LISTED: &str = include_str!("../../../demo/backups/listed.json");

/// About 200 MB a second, so a run of the atelier takes a few seconds on screen.
const BYTES_PER_MS: u64 = 200_000;

const RECORDED_LAST: &str = "2026-11-27T03:00:12Z";
const RECORDED_BYTES: u64 = 412_318_720;
const INTERVAL_HOURS: u64 = 24;
const KEEP: u64 = 14;

fn folder(demo: &Demo) -> PathBuf {
    demo.state.join(demo.server)
}

fn last_run(demo: &Demo) -> PathBuf {
    folder(demo).join("backup__last")
}

fn reset_mark(demo: &Demo) -> PathBuf {
    folder(demo).join("backup__reset")
}

fn config_file(demo: &Demo) -> PathBuf {
    folder(demo).join("backup__config.json")
}

fn configured(demo: &Demo) -> bool {
    let installed_here =
        demo.server == CONFIGURED || installed(demo).iter().any(|id| id == BACKUP_MODULE);

    installed_here && !reset_mark(demo).exists()
}

/// The atelier's bucket, as its recorded backups name it.
fn atelier_config() -> Map<String, Value> {
    let listed: Value = serde_json::from_str(LISTED).unwrap_or(Value::Null);
    let first = &listed[0];
    let location = &first["location"];

    [
        ("endpoint", location["endpoint"].clone()),
        ("region", location["region"].clone()),
        ("bucket", location["bucket"].clone()),
        ("prefix", json!("pupitre")),
        ("path_style", location["path_style"].clone()),
        ("access_key_id", json!("4c1e9a0b7d2f6e3a8b5c")),
        ("recipient", first["recipient"].clone()),
        ("kdf_salt", first["kdf_salt"].clone()),
        ("interval_hours", json!(INTERVAL_HOURS)),
        ("hour", json!(3)),
        ("keep", json!(KEEP)),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

fn config(demo: &Demo) -> Map<String, Value> {
    if !configured(demo) {
        return Map::new();
    }

    std::fs::read_to_string(config_file(demo))
        .ok()
        .and_then(|held| serde_json::from_str(&held).ok())
        .unwrap_or_else(atelier_config)
}

fn moment(ms: u64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp_millis(i64::try_from(ms).unwrap_or_default())
        .unwrap_or_default()
}

fn stamp(ms: u64) -> String {
    moment(ms).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn number(config: &Map<String, Value>, key: &str, fallback: u64) -> u64 {
    config.get(key).and_then(Value::as_u64).unwrap_or(fallback)
}

fn status(demo: &Demo) -> Value {
    let config = config(demo);
    let interval = number(&config, "interval_hours", INTERVAL_HOURS);
    let keep = number(&config, "keep", KEEP);

    if !configured(demo) {
        return json!({ "configured": false, "interval_hours": interval, "keep": keep, "running": false });
    }

    let ran = std::fs::read_to_string(last_run(demo))
        .ok()
        .and_then(|held| held.trim().parse::<u64>().ok());
    let at = ran.map_or_else(
        || (demo.server == CONFIGURED).then(|| RECORDED_LAST.to_owned()),
        |ms| Some(stamp(ms)),
    );
    let mut status = json!({
        "configured": true,
        "interval_hours": interval,
        "keep": keep,
        "running": false,
    });

    if interval > 0 {
        status["next_run_at"] = json!("2026-11-28T03:00:00Z");
    }

    if let Some(at) = at {
        status["last"] = json!({ "at": at, "ok": true, "bytes": RECORDED_BYTES, "warnings": [] });
    }

    status
}

fn part(kind: &str, key: &str, bytes: u64, extra: Value) -> Value {
    let mut part = json!({ "kind": kind, "key": format!("{key}.pupitre"), "bytes": bytes, "sha256": "0".repeat(64) });

    if let (Some(part), Value::Object(extra)) = (part.as_object_mut(), extra) {
        part.extend(extra);
    }

    part
}

/// The recording's projects and its PostgreSQL, as a run of the real agent would carry them.
fn parts(demo: &Demo) -> Vec<Value> {
    let mut parts = vec![
        part("setup", "setup", 18_432, json!({})),
        part(
            "home",
            "home",
            2_310_144,
            json!({ "paths": [".ssh", ".claude"] }),
        ),
        part(
            "database",
            "db-postgres-roles",
            4_096,
            json!({ "engine": "postgres", "name": "*", "format": "pg_roles" }),
        ),
        part(
            "database",
            "db-postgres-flyleaf",
            96_468_992,
            json!({ "engine": "postgres", "name": "flyleaf", "format": "pg_custom" }),
        ),
    ];

    parts.extend(demo.recording.snapshot.projects.iter().map(|project| {
        part(
            "project",
            &format!("project-{}", project.name),
            78_643_200,
            json!({ "name": project.name, "mode": "full" }),
        )
    }));

    parts
}

fn timed(parts: &[Value]) -> Vec<(String, u64)> {
    parts
        .iter()
        .map(|part| {
            let key = part["key"].as_str().unwrap_or_default();
            let bytes = part["bytes"].as_u64().unwrap_or_default();

            (
                key.trim_end_matches(".pupitre").to_owned(),
                120 + bytes / BYTES_PER_MS,
            )
        })
        .collect()
}

fn play(demo: &Demo, timed: &[(String, u64)]) {
    let borrowed: Vec<(&str, u64)> = timed
        .iter()
        .map(|(step, ms)| (step.as_str(), *ms))
        .collect();

    steps(demo.events, BACKUP_MODULE, &borrowed);
}

fn refused(code: &'static str, message: &str, fix: &str) -> Refused {
    Refused {
        code,
        message: message.to_owned(),
        fix: Some(fix.to_owned()),
    }
}

fn run(demo: &Demo) -> Answer {
    if !configured(demo) {
        return Err(refused(
            "module_missing",
            "Backups are not set up on this server.",
            "Set up the bucket in the Backups page, then back up again.",
        ));
    }

    let now = now_ms();
    let parts = parts(demo);

    play(demo, &timed(&parts));

    let _ = std::fs::create_dir_all(folder(demo));
    let _ = std::fs::write(last_run(demo), now.to_string());

    Ok(json!({
        "id": format!("{}-de30a1", moment(now).format("%Y%m%dT%H%M%SZ")),
        "key": format!("pupitre/{}/{}", demo.server, moment(now).format("%Y%m%dT%H%M%SZ")),
        "bytes": RECORDED_BYTES,
        "declared": true,
        "parts": parts,
        "warnings": [],
    }))
}

fn contents(demo: &Demo) -> Value {
    let config = config(demo);
    let excluded = |key: &str, item: &str| {
        config
            .get(key)
            .and_then(Value::as_array)
            .is_some_and(|items| items.iter().any(|one| one == item))
    };
    let projects: Vec<Value> = demo
        .recording
        .snapshot
        .projects
        .iter()
        .enumerate()
        .map(|(index, project)| {
            json!({
                "name": project.name,
                "repo": index != 2,
                "included": !excluded("exclude_projects", &project.name),
            })
        })
        .collect();
    let databases: Vec<Value> = ["flyleaf", "billing"]
        .into_iter()
        .map(|name| {
            let item = format!("postgres:{name}");

            json!({
                "engine": "postgres",
                "name": name,
                "included": !excluded("exclude_databases", &item),
                "item": item,
            })
        })
        .collect();

    json!({ "projects": projects, "databases": databases, "unreadable": [] })
}

/// The backup's configuration in place: the services the backup holds, those the server holds beyond them.
fn restore_setup(demo: &Demo, params: &Value) -> Answer {
    let revert = params["revert"].as_bool() == Some(true);
    let mut timed: Vec<(String, u64)> = vec![
        ("fetch-manifest".to_owned(), 500),
        ("verify-manifest".to_owned(), 300),
    ];

    if revert {
        timed.push(("stop-projects".to_owned(), 900));
    }

    timed.extend([
        ("decrypt-setup".to_owned(), 800),
        ("migrate-configuration".to_owned(), 400),
        ("place-configuration".to_owned(), 500),
    ]);
    play(demo, &timed);

    let mut modules: Vec<String> = demo
        .recording
        .snapshot
        .services
        .iter()
        .map(|service| service.id.clone())
        .collect();

    modules.push(BACKUP_MODULE.to_owned());

    let extra: Vec<String> = installed(demo)
        .into_iter()
        .filter(|id| !modules.contains(id))
        .collect();
    let projects: Vec<&str> = demo
        .recording
        .snapshot
        .projects
        .iter()
        .map(|project| project.name.as_str())
        .collect();
    let id = params["location"]["key"]
        .as_str()
        .and_then(|key| key.split('/').rev().nth(1))
        .unwrap_or("20261127T030012Z-4f2a9c");

    Ok(json!({
        "id": id,
        "modules": modules,
        "defer": [],
        "extra": if revert { extra } else { Vec::new() },
        "projects": projects,
        "dropped": [],
        "parts": parts(demo),
        "warnings": [],
    }))
}

/// The parts asked, then the hosts, the routes and the projects that were running.
fn restore_data(demo: &Demo, params: &Value) -> Answer {
    let asked: Vec<String> = params["parts"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    if asked.is_empty() {
        return Err(refused(
            "bad_request",
            "No part of the backup was named.",
            "Name at least one part to bring back.",
        ));
    }

    let all = parts(demo);
    let chosen: Vec<Value> = all
        .into_iter()
        .filter(|part| asked.iter().any(|key| part["key"] == key.as_str()))
        .collect();
    let projects: Vec<String> = chosen
        .iter()
        .filter(|part| part["kind"] == "project")
        .filter_map(|part| part["name"].as_str().map(str::to_owned))
        .collect();
    let mut timed = self::timed(&chosen);

    timed.push(("hosts".to_owned(), 300));
    timed.push(("routes".to_owned(), 400));
    timed.extend(projects.iter().map(|name| (format!("start:{name}"), 600)));
    play(demo, &timed);

    Ok(json!({
        "restored": asked,
        "failed": [],
        "started": projects,
        "warnings": [],
    }))
}

fn uninstall(demo: &Demo, params: &Value) -> Answer {
    let modules: Vec<String> = params["modules"]
        .as_array()
        .map(|modules| {
            modules
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    for module in &modules {
        steps(
            demo.events,
            module,
            &[("stop", 300), ("remove-config", 500)],
        );
    }

    if modules.iter().any(|module| module == BACKUP_MODULE) {
        let _ = std::fs::create_dir_all(folder(demo));
        let _ = std::fs::write(reset_mark(demo), now_ms().to_string());
        let _ = std::fs::remove_file(config_file(demo));
    }

    Ok(json!({ "failed": [] }))
}

fn module_config(demo: &Demo, params: &Value) -> Answer {
    let id = params["id"].as_str().unwrap_or_default();

    if id != BACKUP_MODULE {
        return Ok(json!({ "id": id, "values": {}, "secrets": [] }));
    }

    let config = config(demo);
    let secrets: Vec<&str> = if config.is_empty() {
        Vec::new()
    } else {
        vec!["secret_access_key"]
    };

    Ok(json!({ "id": id, "values": config, "secrets": secrets }))
}

/// The configuration a setup is about to install is kept as the server would record it.
fn checked(demo: &Demo, params: &Value) {
    let Some(asked) = params["config"][BACKUP_MODULE].as_object() else {
        return;
    };

    let _ = std::fs::create_dir_all(folder(demo));
    let _ = std::fs::remove_file(reset_mark(demo));
    let _ = std::fs::write(config_file(demo), Value::Object(asked.clone()).to_string());
}

/// The recorded catalogue with the backups module, as a real agent lists it.
fn catalog() -> Value {
    let mut catalog: Value = serde_json::from_str(DEMO_CATALOG).unwrap_or(Value::Null);
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap_or(Value::Null);

    if let Some(modules) = catalog["modules"].as_array_mut()
        && !modules.iter().any(|module| module["id"] == BACKUP_MODULE)
    {
        modules.push(manifest);
    }

    catalog
}

pub fn answer(demo: &Demo, cmd: &str, params: &Value) -> Option<Answer> {
    match cmd {
        "catalog" => Some(Ok(catalog())),
        "install.check" => {
            checked(demo, params);
            None
        }
        "module.config" => Some(module_config(demo, params)),
        "backup.status" => Some(Ok(status(demo))),
        "backup.contents" => Some(Ok(contents(demo))),
        "backup.run" => Some(run(demo)),
        "backup.delete" => Some(match params["id"].as_str() {
            Some(id) if !id.is_empty() => Ok(json!({ "deleted": true })),
            _ => Err(refused(
                "bad_request",
                "No backup named.",
                "Name the backup to delete.",
            )),
        }),
        "backup.restore.setup" => Some(restore_setup(demo, params)),
        "backup.restore.data" => Some(restore_data(demo, params)),
        "backup.restore.abort" => Some(Ok(json!({ "done": true }))),
        "uninstall" => Some(uninstall(demo, params)),
        _ => None,
    }
}

#[cfg(test)]
#[path = "backups_flow.rs"]
mod flow;

#[cfg(test)]
mod tests {
    use contract::schema::{
        BackupContentsResult, BackupRestoreDataResult, BackupRestoreSetupResult, BackupRunResult,
        BackupStatusResult,
    };

    use super::*;
    use crate::demo::agent::recording;
    use crate::demo::events::Kept;
    use crate::views::catalog::manifest::CatalogView;

    fn demo_of<T>(server: &'static str, check: impl FnOnce(&Demo, &Kept) -> T) -> T {
        let state = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let held = recording(server).unwrap_or_else(|| panic!("no recording"));
        let kept = Kept::default();
        let demo = Demo {
            server,
            recording: &held,
            state: state.path(),
            events: &kept,
        };

        check(&demo, &kept)
    }

    fn answered<T: serde::de::DeserializeOwned>(answer: Option<Answer>) -> T {
        match answer {
            Some(Ok(value)) => {
                serde_json::from_value(value).unwrap_or_else(|error| panic!("{error}"))
            }
            _ => panic!("no answer"),
        }
    }

    #[test]
    fn a_run_steps_through_each_part_then_moves_the_last_backup() {
        demo_of("demo-atelier", |demo, kept| {
            let before: BackupStatusResult = answered(answer(demo, "backup.status", &json!({})));
            let run: BackupRunResult = answered(answer(demo, "backup.run", &json!({})));
            let after: BackupStatusResult = answered(answer(demo, "backup.status", &json!({})));
            let events = kept.0.borrow();

            assert!(before.configured);
            assert_eq!(run.parts.len(), 4 + demo.recording.snapshot.projects.len());
            assert_eq!(events.len(), 2 * run.parts.len());
            assert_eq!(events[1]["module"], BACKUP_MODULE);
            assert_eq!(events[1]["step"], "setup");
            assert_ne!(
                before.last.map(|last| last.at),
                after.last.map(|last| last.at)
            );
        });
    }

    #[test]
    fn the_laboratory_turns_backups_on_through_the_setup_then_resets_them() {
        demo_of("demo-labo", |demo, _| {
            let status: BackupStatusResult = answered(answer(demo, "backup.status", &json!({})));

            assert!(!status.configured);
            assert!(matches!(
                answer(demo, "backup.run", &json!({})),
                Some(Err(_))
            ));

            let asked = json!({ "modules": [BACKUP_MODULE], "config": { BACKUP_MODULE: { "interval_hours": 6, "keep": 4 } } });

            assert!(answer(demo, "install.check", &asked).is_none());

            let recorded: Value = answered(answer(
                demo,
                "module.config",
                &json!({ "id": BACKUP_MODULE }),
            ));

            assert_eq!(recorded["values"], json!({}));

            let _: Value = answered(answer(
                demo,
                "uninstall",
                &json!({ "modules": [BACKUP_MODULE] }),
            ));

            assert!(reset_mark(demo).exists());
        });
    }

    #[test]
    fn the_catalogue_lists_the_backups_module_and_reads_as_the_screen_reads_it() {
        let view = CatalogView::read(catalog()).unwrap_or_else(|error| panic!("{error}"));

        assert!(view.module(BACKUP_MODULE).is_some());
        assert_eq!(view.manifests.len(), view.modules.len());
    }

    #[test]
    fn a_revert_puts_the_configuration_back_then_the_parts_asked() {
        demo_of("demo-atelier", |demo, kept| {
            let location =
                json!({ "key": "pupitre/demo-atelier/20261126T164501Z-b81d07/manifest.json" });
            let setup: BackupRestoreSetupResult = answered(answer(
                demo,
                "backup.restore.setup",
                &json!({ "location": location, "revert": true, "secrets_stdin": true }),
            ));

            assert_eq!(setup.id, "20261126T164501Z-b81d07");
            assert!(setup.modules.contains(&BACKUP_MODULE.to_owned()));

            let wanted = vec!["home.pupitre", "db-postgres-flyleaf.pupitre"];
            let data: BackupRestoreDataResult = answered(answer(
                demo,
                "backup.restore.data",
                &json!({ "location": location, "parts": wanted, "secrets_stdin": true }),
            ));

            assert_eq!(data.restored.len(), 2);
            assert!(
                kept.0
                    .borrow()
                    .iter()
                    .any(|event| event["step"] == "routes")
            );
        });
    }

    #[test]
    fn the_contents_name_what_a_backup_carries() {
        demo_of("demo-atelier", |demo, _| {
            let contents: BackupContentsResult =
                answered(answer(demo, "backup.contents", &json!({})));

            assert_eq!(
                contents.projects.len(),
                demo.recording.snapshot.projects.len()
            );
            assert!(contents.databases.iter().all(|database| database.included));
        });
    }
}
