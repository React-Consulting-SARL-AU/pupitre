use std::path::PathBuf;

use pupitre_contract::fields::{
    FieldRule, Held, ValidateOptions, matches_format, validate_config, validate_field,
};
use pupitre_contract::schema::Manifest;
use serde_json::{Value, json};

const MODULE: &str = "tool.demo";

fn cases() -> Vec<Value> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../agent/internal/contract/fields.fixtures.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} unreadable: {error}", path.display()));
    let fixtures: Value = serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}"));

    fixtures["cases"].as_array().cloned().unwrap_or_default()
}

// A count stands for that many held values the app could not see.
fn held(case: &Value) -> Held {
    match &case["held"] {
        Value::Array(values) => Held::Values(
            values
                .iter()
                .map(|v| v.as_str().unwrap_or_default().to_string())
                .collect(),
        ),
        Value::Number(count) => Held::Count(count.as_u64().unwrap_or(0) as usize),
        _ => Held::Count(0),
    }
}

fn manifest(connection: Option<&str>, fields: Value) -> Manifest {
    let mut raw = json!({
        "arch": ["amd64"], "category": "tool", "conflicts": [], "fields": fields, "id": MODULE,
        "mandatory": false, "name": "Demo", "requires": [], "resources": { "disk_mb": 0, "ram_mb": 0 },
        "runs": false, "since": "0.1.0", "summary": "A module for the tests",
    });

    if let Some(connection) = connection {
        raw["connection"] = connection.into();
    }

    serde_json::from_value(raw).unwrap_or_else(|error| panic!("manifest: {error}"))
}

fn port() -> Value {
    json!({ "key": "port", "kind": "number", "label": "Port", "max": 65_535, "min": 1024, "required": true })
}

fn codes(manifests: &[Manifest], values: Value, options: &ValidateOptions<'_>) -> Vec<String> {
    let values = values.as_object().cloned().unwrap_or_default();

    validate_config(
        manifests,
        &[MODULE.to_owned()],
        &values,
        &|_, _| Held::Count(0),
        options,
    )
    .into_iter()
    .map(|problem| problem.code)
    .collect()
}

#[test]
fn every_shared_fixture_gets_the_same_verdict_on_both_sides() {
    let cases = cases();
    let mut failures = Vec::new();

    assert!(!cases.is_empty());

    for case in &cases {
        let field: FieldRule = serde_json::from_value(case["field"].clone())
            .unwrap_or_else(|error| panic!("{}: {error}", case["name"]));
        let verdict =
            validate_field(MODULE, &field, &case["value"], &held(case)).map(|problem| problem.code);

        if verdict.as_deref() != case["expect"].as_str() {
            failures.push(format!(
                "{}: expected {}, got {verdict:?}",
                case["name"], case["expect"]
            ));
        }
    }

    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_list_of_secrets_is_weighed_by_its_values_or_only_counted() {
    let providers: FieldRule = serde_json::from_value(json!({
        "items": "secret", "key": "providers", "kind": "list", "label": "Fournisseurs",
        "max": 8, "min": 1, "pattern": "^[A-Za-z0-9 ._-]+:.+$", "required": true,
    }))
    .unwrap_or_default();
    let seen = Held::Values(vec!["openai:sk-1".to_owned(), "sk-2".to_owned()]);

    assert_eq!(
        validate_field(MODULE, &providers, &Value::Null, &seen).map(|problem| problem.code),
        Some("pattern".to_owned())
    );
    assert_eq!(
        validate_field(MODULE, &providers, &Value::Null, &Held::Count(2)),
        None
    );
    assert_eq!(
        validate_field(MODULE, &providers, &Value::Null, &Held::Count(0))
            .map(|problem| problem.code),
        Some("required".to_owned())
    );
}

#[test]
fn a_selection_names_the_module_and_field_of_each_problem() {
    let manifests = [manifest(None, json!([port()]))];
    let values = json!({ MODULE: { "port": 80 } })
        .as_object()
        .cloned()
        .unwrap_or_default();
    let options = ValidateOptions::default();

    let problems = validate_config(
        &manifests,
        &[MODULE.to_owned()],
        &values,
        &|_, _| Held::Count(0),
        &options,
    );
    let unchosen = validate_config(&manifests, &[], &values, &|_, _| Held::Count(0), &options);

    assert_eq!(
        serde_json::to_value(&problems).unwrap_or_default(),
        json!([{ "code": "min", "expected": "1024–65535", "field": "port", "module": MODULE }])
    );
    assert!(unchosen.is_empty());
}

#[test]
fn the_connection_comes_before_the_fields_unless_the_module_waits() {
    let manifests = [manifest(Some("cloudflare"), json!([port()]))];
    let refused = |_: &str| false;
    let given = |_: &str| true;
    let managed = [manifest(
        Some("cloudflare"),
        json!([{ "key": "tunnel_id", "kind": "text", "label": "Tunnel", "managed": true, "required": true }]),
    )];
    let deferred = [MODULE.to_owned()];

    assert_eq!(
        codes(
            &manifests,
            json!({}),
            &ValidateOptions {
                connected: Some(&refused),
                ..ValidateOptions::default()
            }
        ),
        ["connection"]
    );
    assert_eq!(
        codes(
            &manifests,
            json!({}),
            &ValidateOptions {
                connected: Some(&given),
                ..ValidateOptions::default()
            }
        ),
        ["required"]
    );
    assert!(
        codes(
            &manifests,
            json!({}),
            &ValidateOptions {
                connected: Some(&refused),
                deferred: &deferred,
                ..ValidateOptions::default()
            }
        )
        .is_empty()
    );
    assert!(
        codes(
            &managed,
            json!({}),
            &ValidateOptions {
                skip_managed: true,
                ..ValidateOptions::default()
            }
        )
        .is_empty()
    );
}

#[test]
fn the_value_judged_is_the_one_the_module_will_read() {
    let version = json!({ "default": "22", "key": "node_version", "kind": "version", "label": "Node", "options": ["24", "22", "20"] });
    let mut defaulted = port();
    defaulted["default"] = json!(5432);
    let manifests = [manifest(None, json!([version, defaulted]))];
    let options = ValidateOptions::default();

    assert!(codes(&manifests, json!({}), &options).is_empty());
    assert_eq!(
        codes(&manifests, json!({ MODULE: { "port": 80 } }), &options),
        ["min"]
    );
    assert!(codes(&manifests, json!({ MODULE: { "port": null } }), &options).is_empty());
}

#[test]
fn texts_and_lists_are_normalized_as_they_were_judged() {
    let manifest = manifest(
        None,
        json!([
            { "key": "domain", "kind": "text", "label": "Domain", "format": "domain", "required": false },
            { "key": "hosts", "kind": "list", "label": "Hosts", "format": "hostname", "items": "text", "required": false },
            { "key": "keys", "kind": "list", "label": "Keys", "items": "secret", "required": false },
        ]),
    );
    let values = json!({ "domain": "  Acme.TEST ", "hosts": [" A.test", 3], "keys": [" Kept "], "other": " x " });

    let normalized = pupitre_contract::fields::normalize_values(
        &manifest,
        values.as_object().unwrap_or(&serde_json::Map::new()),
    );

    assert_eq!(
        Value::Object(normalized),
        json!({ "domain": "acme.test", "hosts": ["a.test", 3], "keys": [" Kept "], "other": " x " })
    );
}

#[test]
fn every_format_refuses_an_empty_value_and_a_port_is_bounded() {
    for (format, _) in pupitre_contract::schema::FIELD_FORMATS {
        assert!(!matches_format(format, ""), "{format}");
    }

    assert!(matches_format("port", "1"));
    assert!(matches_format("port", "65535"));
    assert!(!matches_format("port", "65536"));
    assert!(!matches_format("port", "0"));
    assert!(matches_format("unknown", "anything"));
}
