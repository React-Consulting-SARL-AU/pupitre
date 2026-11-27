use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Answer, Demo, Refused};
use crate::demo::events::steps;
use crate::demo::now_ms;

/// The atelier backs up every day at 3:00; the laboratory has no bucket yet.
const CONFIGURED: &str = "demo-atelier";

const BACKUP_MODULE: &str = "core.backup";

/// About 200 MB a second, so a run of the atelier takes a few seconds on screen.
const BYTES_PER_MS: u64 = 200_000;

const RECORDED_LAST: &str = "2026-11-27T03:00:12Z";
const RECORDED_BYTES: u64 = 412_318_720;

fn last_run(demo: &Demo) -> PathBuf {
    demo.state.join(demo.server).join("backup__last")
}

fn moment(ms: u64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp_millis(i64::try_from(ms).unwrap_or_default())
        .unwrap_or_default()
}

fn stamp(ms: u64) -> String {
    moment(ms).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn status(demo: &Demo) -> Value {
    if demo.server != CONFIGURED {
        return json!({ "configured": false, "interval_hours": 24, "keep": 14, "running": false });
    }

    let at = std::fs::read_to_string(last_run(demo))
        .ok()
        .and_then(|held| held.trim().parse::<u64>().ok())
        .map_or_else(|| RECORDED_LAST.to_owned(), stamp);

    json!({
        "configured": true,
        "interval_hours": 24,
        "keep": 14,
        "running": false,
        "next_run_at": "2026-11-28T03:00:00Z",
        "last": { "at": at, "ok": true, "bytes": RECORDED_BYTES, "warnings": [] },
    })
}

fn part(kind: &str, key: &str, bytes: u64, extra: Value) -> Value {
    let mut part = json!({ "kind": kind, "key": format!("{key}.pupitre"), "bytes": bytes, "sha256": "0".repeat(64) });

    if let (Some(part), Value::Object(extra)) = (part.as_object_mut(), extra) {
        part.extend(extra);
    }

    part
}

/// The recording's projects and its PostgreSQL go up whole, as a run of the real agent would carry them.
fn run(demo: &Demo) -> Answer {
    if demo.server != CONFIGURED {
        return Err(Refused {
            code: "module_missing",
            message: "Backups are not set up on this server.".to_owned(),
            fix: Some("Set up the bucket in the Backups page, then back up again.".to_owned()),
        });
    }

    let now = now_ms();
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

    let timed: Vec<(&str, u64)> = parts
        .iter()
        .map(|part| {
            let key = part["key"].as_str().unwrap_or_default();
            let bytes = part["bytes"].as_u64().unwrap_or_default();

            (key.trim_end_matches(".pupitre"), 120 + bytes / BYTES_PER_MS)
        })
        .collect();

    steps(demo.events, BACKUP_MODULE, &timed);

    let _ = std::fs::create_dir_all(demo.state.join(demo.server));
    let _ = std::fs::write(last_run(demo), now.to_string());

    Ok(json!({
        "id": format!("{}-de30a1", moment(now).format("%Y%m%dT%H%M%SZ")),
        "key": format!("pupitre/{}/backup", demo.server),
        "bytes": RECORDED_BYTES,
        "declared": true,
        "parts": parts,
        "warnings": [],
    }))
}

pub fn answer(demo: &Demo, cmd: &str, params: &Value) -> Option<Answer> {
    match cmd {
        "backup.status" => Some(Ok(status(demo))),
        "backup.run" => Some(run(demo)),
        "backup.delete" => Some(match params["id"].as_str() {
            Some(id) if !id.is_empty() => Ok(json!({ "deleted": true })),
            _ => Err(Refused {
                code: "bad_request",
                message: "No backup named.".to_owned(),
                fix: None,
            }),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use contract::schema::{BackupRunResult, BackupStatusResult};

    use super::*;
    use crate::demo::agent::recording;
    use crate::demo::events::Kept;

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
            assert_eq!(events[1]["status"], "ok");
            assert_ne!(
                before.last.map(|last| last.at),
                after.last.map(|last| last.at)
            );
        });
    }

    #[test]
    fn the_laboratory_has_no_backups_set_up() {
        demo_of("demo-labo", |demo, _| {
            let status: BackupStatusResult = answered(answer(demo, "backup.status", &json!({})));

            assert!(!status.configured);
            assert!(matches!(
                answer(demo, "backup.run", &json!({})),
                Some(Err(_))
            ));
        });
    }
}
