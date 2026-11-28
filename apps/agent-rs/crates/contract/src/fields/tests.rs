use serde_json::json;

use super::*;
use crate::{FORMAT_IDENTIFIER, FORMAT_PATH, FORMAT_SIZE, FORMAT_TIMEZONE, FORMAT_URL, ITEMS_SECRET, decode, validate};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../agent/internal/contract/fields.fixtures.json");

#[derive(Deserialize)]
struct FieldCase {
    name: String,
    field: Field,
    #[serde(default)]
    value: Value,
    #[serde(default)]
    held: Value,
    expect: Option<String>,
}

impl FieldCase {
    // A count stands for that many held values the app could not see but the agent always does.
    fn held(&self) -> Vec<String> {
        match &self.held {
            Value::Array(values) => values.iter().map(string_of).collect(),
            Value::Number(count) => vec!["held".to_string(); count.to_string().parse().unwrap()],
            _ => Vec::new(),
        }
    }
}

fn field_cases() -> Vec<FieldCase> {
    #[derive(Deserialize)]
    struct Document {
        cases: Vec<FieldCase>,
    }

    let raw = std::fs::read(FIXTURES).expect("fields.fixtures.json");
    let document: Document = gocompat::json::unmarshal(&raw).expect("read fixtures");
    assert!(!document.cases.is_empty());

    document.cases
}

#[test]
fn fields_agree_with_the_app() {
    for case in field_cases() {
        let held = case.held();
        let problem = validate_field("tool.demo", &case.field, &case.value, &|_, _| held.clone());

        assert_eq!(problem.as_ref().map(|problem| problem.code.clone()), case.expect, "{}", case.name);
    }
}

#[test]
fn every_problem_carries_a_phrase() {
    for case in field_cases().into_iter().filter(|case| case.expect.is_some()) {
        let held = case.held();
        let problem = validate_field("tool.demo", &case.field, &case.value, &|_, _| held.clone());

        assert!(problem.is_some_and(|problem| !problem.message.is_empty()), "{}: a problem without a phrase", case.name);
    }
}

#[test]
fn every_fixture_field_is_contract_valid() {
    for case in field_cases() {
        let value = decode(&gocompat::json::marshal(&case.field)).unwrap();

        validate("Field", &value).unwrap_or_else(|error| panic!("{}: {error}", case.name));
    }
}

#[test]
fn every_format_has_a_pattern() {
    for format in [
        FORMAT_PORT,
        FORMAT_HOSTNAME,
        FORMAT_DOMAIN,
        FORMAT_EMAIL,
        FORMAT_IDENTIFIER,
        FORMAT_PATH,
        FORMAT_TIMEZONE,
        FORMAT_SIZE,
        FORMAT_URL,
    ] {
        assert!(FORMAT_PATTERNS.contains_key(format), "format {format} has no pattern in the contract");
        assert!(!matches_format(format, ""), "format {format} accepts an empty value");
    }
}

#[test]
fn an_absent_value_falls_back_on_the_manifest_default() {
    let manifest = Manifest {
        id: "db.postgres".into(),
        fields: vec![
            Field {
                key: "version".into(),
                kind: FIELD_VERSION.into(),
                label: "Version".into(),
                options: Some(vec!["18".into(), "17".into()]),
                default: Some(json!("17")),
                ..Default::default()
            },
            Field {
                key: "port".into(),
                kind: FIELD_NUMBER.into(),
                label: "Port".into(),
                required: true,
                default: Some(json!(5432)),
                min: 1024,
                max: 65535,
                ..Default::default()
            },
            Field {
                key: "app_role".into(),
                kind: FIELD_TEXT.into(),
                label: "Rôle".into(),
                format: FORMAT_IDENTIFIER.into(),
                required: true,
                default: Some(json!("app")),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let held = |_: &str, _: &str| Vec::new();

    assert!(validate_module(&manifest, &BTreeMap::new(), &held).is_empty());

    let sent = BTreeMap::from([("port".to_string(), json!(80))]);
    let problems = validate_module(&manifest, &sent, &held);

    assert_eq!(problems.len(), 1);
    assert_eq!((problems[0].field.as_str(), problems[0].code.as_str()), ("port", PROBLEM_MIN));
}

#[test]
fn a_secret_holding_a_line_break_or_a_nul_is_refused() {
    let single =
        Field { key: "password".into(), kind: FIELD_SECRET.into(), label: "Mot de passe".into(), required: true, ..Default::default() };
    let list =
        Field { key: "keys".into(), kind: FIELD_LIST.into(), items: ITEMS_SECRET.into(), label: "Clés".into(), ..Default::default() };

    for value in ["s3cret\nrename-command CONFIG \"\"", "s3cret\r", "s3cr\0et"] {
        let problem = validate_field("db.redis", &single, &Value::Null, &|_, _| vec![value.to_string()]);
        assert_eq!(problem.map(|problem| problem.code), Some(PROBLEM_PATTERN.to_string()));

        let problem = validate_field("ai.hermes", &list, &Value::Null, &|_, _| vec!["fine".to_string(), value.to_string()]);
        assert_eq!(problem.map(|problem| problem.code), Some(PROBLEM_PATTERN.to_string()));
    }

    let fine = "s3cret with spaces, quotes \" and ' and a tab\ttoo";
    assert!(validate_field("db.redis", &single, &Value::Null, &|_, _| vec![fine.to_string()]).is_none());
}

#[test]
fn the_values_a_module_reads_are_the_ones_that_were_judged() {
    let manifest = Manifest {
        id: "exposure.caddy".into(),
        fields: vec![
            Field {
                key: "domain".into(),
                kind: FIELD_TEXT.into(),
                label: "Domaine".into(),
                format: FORMAT_DOMAIN.into(),
                ..Default::default()
            },
            Field {
                key: "app_role".into(),
                kind: FIELD_TEXT.into(),
                label: "Rôle".into(),
                format: FORMAT_IDENTIFIER.into(),
                ..Default::default()
            },
            Field {
                key: "hosts".into(),
                kind: FIELD_LIST.into(),
                label: "Hôtes".into(),
                format: FORMAT_HOSTNAME.into(),
                ..Default::default()
            },
            Field { key: "port".into(), kind: FIELD_NUMBER.into(), label: "Port".into(), ..Default::default() },
            Field {
                key: "engine".into(),
                kind: FIELD_SELECT.into(),
                label: "Moteur".into(),
                options: Some(vec!["mysql".into()]),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let sent: BTreeMap<String, Value> = serde_json::from_value(json!({
        "domain": "  Flyleaf.DEV \n",
        "app_role": " app ",
        "hosts": [" API.flyleaf.dev", "web.flyleaf.dev "],
        "port": 443,
        "engine": "mysql",
        "unknown": " kept as sent ",
    }))
    .unwrap();

    let want: BTreeMap<String, Value> = serde_json::from_value(json!({
        "domain": "flyleaf.dev",
        "app_role": "app",
        "hosts": ["api.flyleaf.dev", "web.flyleaf.dev"],
        "port": 443,
        "engine": "mysql",
        "unknown": " kept as sent ",
    }))
    .unwrap();

    assert_eq!(normalize_values(&manifest, &sent), want);
    assert_eq!(sent["domain"], json!("  Flyleaf.DEV \n"));
}
