use std::path::PathBuf;

use serde_json::Value;

include!(concat!(env!("OUT_DIR"), "/roundtrip.rs"));

fn electron_fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../desktop/src/main/__tests__/fixtures")
}

fn pascal(command: &str) -> String {
    command
        .split(['.', '_'])
        .map(|part| {
            let mut letters = part.chars();
            letters
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + letters.as_str())
                .unwrap_or_default()
        })
        .collect()
}

/// A whole number recorded for a `number` field comes back as a float: the same value, spelled otherwise.
fn same(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| same(left, right))
        }
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .all(|(key, value)| right.get(key).is_some_and(|held| same(value, held)))
        }
        _ => left == right,
    }
}

/// Read into the generated type and written back: anything a type drops shows as a difference.
fn held(definition: &str, value: &Value, place: &str, failures: &mut Vec<String>) -> bool {
    match roundtrip(definition, value.clone()) {
        None => false,
        Some(Err(error)) => {
            failures.push(format!("{place} {definition}: {error}"));
            true
        }
        Some(Ok(written)) if !same(&written, value) => {
            failures.push(format!(
                "{place} {definition}: {value} came back as {written}"
            ));
            true
        }
        Some(Ok(_)) => true,
    }
}

const UNKNOWN: &str = "added_by_a_newer_agent";

/// What a newer agent could send: a key this app has never heard of, in every object at every depth.
/// It carries a copy of a sibling's value, so in a map it is an entry of the right kind, and in a record a stranger.
fn with_unknown_keys(value: &Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut grown: serde_json::Map<String, Value> = object
                .iter()
                .map(|(key, held)| (key.clone(), with_unknown_keys(held)))
                .collect();
            let sibling = object.values().next().cloned().unwrap_or(Value::from(1));
            grown.insert(UNKNOWN.to_owned(), sibling);
            Value::Object(grown)
        }
        Value::Array(items) => Value::Array(items.iter().map(with_unknown_keys).collect()),
        other => other.clone(),
    }
}

/// An open map keeps the stranger as one of its entries; everything else drops it.
fn without_unknown_keys(value: &Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .iter()
                .filter(|(key, _)| key.as_str() != UNKNOWN)
                .map(|(key, held)| (key.clone(), without_unknown_keys(held)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(without_unknown_keys).collect()),
        other => other.clone(),
    }
}

/// Every `(place, definition, value)` the Electron transcripts record as an answer or an event.
fn recorded() -> Vec<(String, String, Value)> {
    let mut found = Vec::new();
    let entries = std::fs::read_dir(electron_fixtures())
        .unwrap_or_else(|error| panic!("Electron fixtures unreadable: {error}"));

    for entry in entries.flatten() {
        let path = entry.path();

        if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
            continue;
        }

        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut command = String::new();

        for (number, line) in text.lines().enumerate() {
            let place = format!("{}:{}", path.display(), number + 1);

            if let Some(request) = line.strip_prefix("> ") {
                let request: Value = serde_json::from_str(request)
                    .unwrap_or_else(|error| panic!("{place}: {error}"));

                command = request["cmd"].as_str().unwrap_or_default().to_owned();
                continue;
            }

            let Some(reply) = line.strip_prefix("< ") else {
                continue;
            };
            let Ok(reply) = serde_json::from_str::<Value>(reply) else {
                continue;
            };

            match reply["event"].as_str() {
                Some(event) => {
                    found.push((place, format!("{}Event", pascal(event)), reply.clone()))
                }
                None if reply["ok"] == Value::Bool(true) => found.push((
                    place,
                    format!("{}Result", pascal(&command)),
                    reply["result"].clone(),
                )),
                None => {}
            }
        }
    }

    found
}

#[test]
fn an_answer_from_a_newer_agent_still_reads_and_loses_nothing_known() {
    let mut checked = 0;
    let mut catalogues = 0;
    let mut failures = Vec::new();

    for (place, definition, value) in recorded() {
        match roundtrip(&definition, with_unknown_keys(&value)) {
            None => continue,
            Some(Err(error)) => failures.push(format!("{place} {definition}: {error}")),
            Some(Ok(written)) if !same(&without_unknown_keys(&written), &value) => {
                failures.push(format!("{place} {definition}: lost something known"));
            }
            Some(Ok(_)) => {}
        }

        checked += 1;
        catalogues += usize::from(definition == "CatalogResult");
    }

    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        checked > 100 && catalogues > 0,
        "{checked} answers, {catalogues} catalogues"
    );
}

#[test]
fn every_recorded_answer_and_event_comes_back_unchanged() {
    let mut checked = 0;
    let mut failures = Vec::new();

    for (place, definition, value) in recorded() {
        if held(&definition, &value, &place, &mut failures) {
            checked += 1;
        }
    }

    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        checked > 100,
        "only {checked} recorded answers found: the Electron fixtures moved?"
    );
}
