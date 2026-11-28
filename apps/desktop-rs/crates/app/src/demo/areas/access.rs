use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Answer, Demo, Refused};

const KEYS: &str = include_str!("../../../demo/access/keys.json");

/// The ids a gesture revoked, one per line, so the next `access.list` no longer lists them.
fn revoked_file(demo: &Demo) -> PathBuf {
    demo.state.join(format!("{}__revoked", demo.server))
}

/// The keys a gesture created, one JSON object per line: the hash stays with the server, never shown back.
fn created_file(demo: &Demo) -> PathBuf {
    demo.state.join(format!("{}__created", demo.server))
}

fn revoked(demo: &Demo) -> Vec<String> {
    std::fs::read_to_string(revoked_file(demo))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn created(demo: &Demo) -> Vec<Value> {
    std::fs::read_to_string(created_file(demo))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn listed(demo: &Demo) -> Vec<Value> {
    let gone = revoked(demo);
    let recorded: Value = serde_json::from_str(KEYS).unwrap_or(Value::Null);

    recorded["keys"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .chain(created(demo))
        .filter(|key| {
            key["id"]
                .as_str()
                .is_none_or(|id| !gone.iter().any(|held| held == id))
        })
        .collect()
}

fn create(demo: &Demo, params: &Value) -> Answer {
    let id = params["id"].as_str().unwrap_or_default();

    if listed(demo).iter().any(|key| key["id"] == id) {
        return Err(Refused {
            code: "conflict",
            message: format!("An access key {id} already exists on this server."),
            fix: Some("Create the key again: another id is drawn.".to_owned()),
        });
    }

    let key = json!({
        "id": id,
        "name": params["name"],
        "projects": params["projects"],
        "created_at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    });
    let mut lines: Vec<String> = created(demo).iter().map(Value::to_string).collect();

    lines.push(key.to_string());
    let _ = std::fs::write(created_file(demo), lines.join("\n"));

    Ok(key)
}

pub fn answer(demo: &Demo, cmd: &str, params: &Value) -> Option<Answer> {
    match cmd {
        "access.list" => Some(Ok(json!({ "keys": listed(demo) }))),
        "access.create" => Some(create(demo, params)),
        "access.revoke" => {
            let id = params["id"].as_str().unwrap_or_default().to_owned();

            if !listed(demo).iter().any(|key| key["id"] == id.as_str()) {
                return Some(Err(Refused {
                    code: "not_found",
                    message: format!("No access key {id} on this server."),
                    fix: Some("Read the list of keys again.".to_owned()),
                }));
            }

            let mut gone = revoked(demo);

            gone.push(id.clone());
            let _ = std::fs::write(revoked_file(demo), gone.join("\n"));

            Some(Ok(json!({ "id": id })))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::agent::{Recording, recording};
    use crate::demo::events::Silent;

    fn on(state: &std::path::Path, held: &Recording, test: impl FnOnce(&Demo)) {
        let demo = Demo {
            server: "demo-atelier",
            recording: held,
            state,
            events: &Silent,
        };

        test(&demo);
    }

    #[test]
    fn a_revoked_key_leaves_the_list_and_cannot_be_revoked_twice() {
        let state = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let held = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));

        on(state.path(), &held, |demo| {
            let before = listed(demo).len();

            assert!(matches!(
                answer(demo, "access.revoke", &json!({ "id": "p3rt9wza6c2e" })),
                Some(Ok(_))
            ));
            assert_eq!(listed(demo).len(), before - 1);
            assert!(matches!(
                answer(demo, "access.revoke", &json!({ "id": "p3rt9wza6c2e" })),
                Some(Err(_))
            ));
        });
    }

    #[test]
    fn a_created_key_is_listed_without_its_hash() {
        let state = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let held = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let params = json!({ "id": "n3wk3y000000", "name": "CI", "hash": "ab", "projects": null });

        on(state.path(), &held, |demo| {
            assert!(matches!(
                answer(demo, "access.create", &params),
                Some(Ok(_))
            ));
            assert!(matches!(
                answer(demo, "access.create", &params),
                Some(Err(_))
            ));

            let listed = listed(demo);
            let made = listed.iter().find(|key| key["id"] == "n3wk3y000000");

            assert!(made.is_some_and(|key| key.get("hash").is_none() && key["name"] == "CI"));
        });
    }
}
