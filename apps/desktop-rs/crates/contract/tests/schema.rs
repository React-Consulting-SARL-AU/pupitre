use std::cell::Cell;
use std::path::PathBuf;

/// Past the widest union every branch has had its turn; later enum values change no shape.
const BRANCHES: usize = 12;

use pupitre_contract::{
    ActionResult, HelloParams, HelloResult, LogEvent, ProjectBranchesResult,
    ProjectGitStatusResult, ProjectLogsParams, ProjectLogsResult, ProjectName, ProjectSyncResult,
    ProjectTarget, ProjectsList, SnapshotResult,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

fn schema() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../agent/internal/contract/schema.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} unreadable: {error}", path.display()));

    serde_json::from_str(&text).unwrap_or_else(|error| panic!("schema.json: {error}"))
}

/// `branch` picks the option of every union and the value of every enum, so each branch gets its turn.
struct Schema {
    root: Value,
    branch: Cell<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum Fill {
    Every,
    Required,
}

impl Schema {
    fn definition(&self, name: &str) -> &Value {
        self.root
            .pointer(&format!("/$defs/{name}"))
            .unwrap_or_else(|| panic!("no definition {name} in schema.json"))
    }

    fn resolve<'a>(&'a self, node: &'a Value) -> &'a Value {
        match node.get("$ref").and_then(Value::as_str) {
            Some(reference) => {
                let pointer = reference.trim_start_matches('#');

                self.resolve(
                    self.root
                        .pointer(pointer)
                        .unwrap_or_else(|| panic!("dangling {reference}")),
                )
            }
            None => node,
        }
    }

    fn example(&self, node: &Value, fill: Fill, drop: &[String], here: &mut Vec<String>) -> Value {
        let node = self.resolve(node);

        let pick =
            |values: &Vec<Value>| values.get(self.branch.get() % values.len().max(1)).cloned();

        if let Some(option) = node
            .get("anyOf")
            .or_else(|| node.get("oneOf"))
            .and_then(Value::as_array)
            .and_then(pick)
        {
            return self.example(&option, fill, drop, here);
        }

        if let Some(constant) = node.get("const") {
            return constant.clone();
        }

        if let Some(value) = node.get("enum").and_then(Value::as_array).and_then(pick) {
            return value;
        }

        let kind = match node.get("type") {
            Some(Value::Array(kinds)) => kinds
                .iter()
                .filter_map(Value::as_str)
                .find(|k| *k != "null"),
            other => other.and_then(Value::as_str),
        };

        match kind {
            Some("string") => json!("/x"),
            Some("integer") => json!(1),
            Some("number") => json!(1.5),
            Some("boolean") => json!(true),
            Some("null") => Value::Null,
            Some("array") => self.array(node, fill, drop, here),
            Some("object") | None => self.object(node, fill, drop, here),
            Some(other) => panic!("unhandled schema type {other}"),
        }
    }

    fn array(&self, node: &Value, fill: Fill, drop: &[String], here: &mut Vec<String>) -> Value {
        if let Some(items) = node.get("prefixItems").and_then(Value::as_array) {
            return Value::Array(
                items
                    .iter()
                    .map(|item| self.example(item, fill, drop, here))
                    .collect(),
            );
        }

        let item = node.get("items").cloned().unwrap_or(json!({}));

        here.push("[]".to_owned());
        let value = self.example(&item, fill, drop, here);
        here.pop();

        Value::Array(vec![value])
    }

    fn object(&self, node: &Value, fill: Fill, drop: &[String], here: &mut Vec<String>) -> Value {
        let required = required_of(node);
        let mut object = Map::new();

        if let Some(properties) = node.get("properties").and_then(Value::as_object) {
            for (key, property) in properties {
                here.push(key.clone());

                let wanted = fill == Fill::Every || required.contains(key);

                if wanted && here.as_slice() != drop {
                    object.insert(key.clone(), self.example(property, fill, drop, here));
                }

                here.pop();
            }
        } else if let Some(values) = node.get("additionalProperties").filter(|v| v.is_object()) {
            object.insert("key".to_owned(), self.example(values, fill, drop, here));
        }

        Value::Object(object)
    }

    fn required_paths(&self, node: &Value, here: &mut Vec<String>, found: &mut Vec<Vec<String>>) {
        let node = self.resolve(node);

        if let Some(first) = node
            .get("anyOf")
            .or_else(|| node.get("oneOf"))
            .and_then(Value::as_array)
            .and_then(|options| options.first())
        {
            return self.required_paths(first, here, found);
        }

        if let Some(items) = node.get("items").filter(|items| items.is_object()) {
            here.push("[]".to_owned());
            self.required_paths(items, here, found);
            here.pop();
        }

        let required = required_of(node);

        if let Some(properties) = node.get("properties").and_then(Value::as_object) {
            for (key, property) in properties {
                here.push(key.clone());

                if required.contains(key) {
                    found.push(here.clone());
                    self.required_paths(property, here, found);
                }

                here.pop();
            }
        }
    }
}

fn required_of(node: &Value) -> Vec<String> {
    node.get("required")
        .and_then(Value::as_array)
        .map(|keys| {
            keys.iter()
                .filter_map(|key| key.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn same_keys(expected: &Value, actual: &Value, path: &str) {
    match (expected, actual) {
        (Value::Object(want), Value::Object(have)) => {
            let mut wanted: Vec<_> = want.keys().collect();
            let mut held: Vec<_> = have.keys().collect();

            wanted.sort();
            held.sort();

            assert_eq!(held, wanted, "properties differ at {path}");

            for (key, value) in want {
                same_keys(value, &have[key], &format!("{path}.{key}"));
            }
        }
        (Value::Array(want), Value::Array(have)) => {
            if let (Some(first), Some(held)) = (want.first(), have.first()) {
                same_keys(first, held, &format!("{path}[]"));
            }
        }
        _ => {}
    }
}

fn first_difference(sent: &Value, back: &Value, path: &str) -> String {
    match (sent, back) {
        (Value::Object(want), Value::Object(have)) => want
            .keys()
            .chain(have.keys())
            .find_map(|key| match (want.get(key), have.get(key)) {
                (Some(left), Some(right)) if left != right => {
                    Some(first_difference(left, right, &format!("{path}.{key}")))
                }
                (Some(left), None) => Some(format!("{path}.{key} = {left} was dropped")),
                (None, Some(right)) => Some(format!("{path}.{key} = {right} was added")),
                _ => None,
            })
            .unwrap_or_default(),
        (Value::Array(want), Value::Array(have)) if want.len() == have.len() => want
            .iter()
            .zip(have)
            .enumerate()
            .find(|(_, (left, right))| left != right)
            .map(|(index, (left, right))| {
                first_difference(left, right, &format!("{path}[{index}]"))
            })
            .unwrap_or_default(),
        _ => format!("{path}: {sent} came back as {back}"),
    }
}

fn held_to<T: Serialize + DeserializeOwned>(definition: &str) {
    let schema = Schema {
        root: schema(),
        branch: Cell::new(0),
    };
    let node = schema.definition(definition).clone();
    let every = schema.example(&node, Fill::Every, &[], &mut Vec::new());

    let read: T = serde_json::from_value(every.clone())
        .unwrap_or_else(|error| panic!("{definition} with every field: {error}"));
    let written = serde_json::to_value(&read).unwrap_or_else(|error| panic!("{error}"));

    same_keys(&every, &written, definition);

    let minimal = schema.example(&node, Fill::Required, &[], &mut Vec::new());

    serde_json::from_value::<T>(minimal)
        .unwrap_or_else(|error| panic!("{definition} with only its required fields: {error}"));

    let mut paths = Vec::new();

    schema.required_paths(&node, &mut Vec::new(), &mut paths);

    for path in paths {
        let missing = schema.example(&node, Fill::Required, &path, &mut Vec::new());

        assert!(
            serde_json::from_value::<T>(missing).is_err(),
            "{definition} accepts a value without its required {}",
            path.join(".")
        );
    }
}

#[test]
fn hello() {
    held_to::<HelloParams>("HelloParams");
    held_to::<HelloResult>("HelloResult");
}

#[test]
fn snapshot() {
    held_to::<SnapshotResult>("SnapshotResult");
    held_to::<ProjectsList>("ProjectListResult");
}

#[test]
fn project_actions() {
    held_to::<ProjectTarget>("ProjectUpParams");
    held_to::<ProjectTarget>("ProjectDownParams");
    held_to::<ProjectTarget>("ProjectRestartParams");
    held_to::<ActionResult>("ProjectUpResult");
    held_to::<ActionResult>("ProjectDownResult");
    held_to::<ActionResult>("ProjectRestartResult");
}

#[test]
fn project_logs() {
    held_to::<ProjectLogsParams>("ProjectLogsParams");
    held_to::<ProjectLogsResult>("ProjectLogsResult");
    held_to::<LogEvent>("LogEvent");
}

#[test]
fn project_git() {
    held_to::<ProjectName>("ProjectGitStatusParams");
    held_to::<ProjectGitStatusResult>("ProjectGitStatusResult");
    held_to::<ProjectName>("ProjectBranchesParams");
    held_to::<ProjectBranchesResult>("ProjectBranchesResult");
    held_to::<ProjectName>("ProjectSyncParams");
    held_to::<ProjectSyncResult>("ProjectSyncResult");
}

include!(concat!(env!("OUT_DIR"), "/roundtrip.rs"));

#[test]
fn every_definition_has_a_generated_type_held_to_the_schema() {
    let schema = Schema {
        root: schema(),
        branch: Cell::new(0),
    };
    let definitions = schema.root["$defs"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let mut failures = Vec::new();

    // Every branch of every union and every value of every enum, written back exactly as it was read.
    for branch in 0..BRANCHES {
        schema.branch.set(branch);

        for (name, node) in &definitions {
            for fill in [Fill::Every, Fill::Required] {
                let example = schema.example(node, fill, &[], &mut Vec::new());

                match roundtrip(name, example.clone()) {
                    None => failures.push(format!("{name}: no generated type")),
                    Some(Err(error)) => failures.push(format!("{name} branch {branch}: {error}")),
                    Some(Ok(written)) if written != example => failures.push(format!(
                        "{name} branch {branch}: {}",
                        first_difference(&example, &written, "")
                    )),
                    Some(Ok(_)) => {}
                }
            }
        }
    }

    failures.dedup();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_response_is_told_apart_by_its_ok_as_the_shared_schema_does() {
    let error = json!({ "code": "internal", "message": "no" });

    assert!(matches!(
        roundtrip("Response", json!({ "id": 1, "ok": true, "result": {} })),
        Some(Ok(_))
    ));
    assert!(matches!(
        roundtrip("Response", json!({ "id": 1, "ok": false, "error": error })),
        Some(Ok(_))
    ));
    assert!(matches!(
        roundtrip("Response", json!({ "id": 1, "ok": false, "result": {} })),
        Some(Err(_))
    ));
    assert!(matches!(
        roundtrip("Response", json!({ "id": 1, "ok": true, "error": error })),
        Some(Err(_))
    ));
    assert!(matches!(
        roundtrip("Response", json!({ "id": 1, "ok": "yes", "result": {} })),
        Some(Err(_))
    ));
}

#[test]
fn the_protocol_version_is_the_schema_one() {
    assert_eq!(
        schema()["protocol"].as_u64(),
        Some(u64::from(pupitre_contract::PROTOCOL_VERSION))
    );
}
