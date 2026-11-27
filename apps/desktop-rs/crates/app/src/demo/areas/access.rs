use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Answer, Demo, Refused};

const KEYS: &str = include_str!("../../../demo/access/keys.json");

/// The ids a gesture revoked, one per line, so the next `access.list` no longer lists them.
fn revoked_file(demo: &Demo) -> PathBuf {
    demo.state.join(format!("{}__revoked", demo.server))
}

fn revoked(demo: &Demo) -> Vec<String> {
    std::fs::read_to_string(revoked_file(demo))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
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
        .filter(|key| {
            key["id"]
                .as_str()
                .is_none_or(|id| !gone.iter().any(|held| held == id))
        })
        .collect()
}

pub fn answer(demo: &Demo, cmd: &str, params: &Value) -> Option<Answer> {
    match cmd {
        "access.list" => Some(Ok(json!({ "keys": listed(demo) }))),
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
    use crate::demo::agent::recording;
    use crate::demo::events::Silent;

    #[test]
    fn a_revoked_key_leaves_the_list_and_cannot_be_revoked_twice() {
        let state = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let held = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let demo = Demo {
            server: "demo-atelier",
            recording: &held,
            state: state.path(),
            events: &Silent,
        };
        let before = listed(&demo).len();

        assert!(matches!(
            answer(&demo, "access.revoke", &json!({ "id": "p3Rt9wZa" })),
            Some(Ok(_))
        ));
        assert_eq!(listed(&demo).len(), before - 1);
        assert!(matches!(
            answer(&demo, "access.revoke", &json!({ "id": "p3Rt9wZa" })),
            Some(Err(_))
        ));
    }
}
