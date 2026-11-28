use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::schema::{FIELD_FORMATS, Field, Manifest};

const PORT_MIN: i64 = 1;
const PORT_MAX: i64 = 65535;

// A line break or a nul would end the configuration line a secret is written into and start another.
pub const SECRET_PATTERN: &str = r"^[^\r\n\x00]*$";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldRule {
    pub key: String,
    pub kind: String,
    pub required: bool,
    pub min: i64,
    pub max: i64,
    pub min_length: usize,
    pub max_length: usize,
    pub format: String,
    pub pattern: String,
    pub options: Vec<String>,
    pub items: String,
    pub default: Value,
    /// Filled by Pupitre rather than typed: an install may skip it.
    pub managed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldProblem {
    pub module: String,
    pub field: String,
    pub code: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub expected: String,
}

static FORMATS: LazyLock<HashMap<&'static str, Regex>> = LazyLock::new(|| {
    FIELD_FORMATS
        .iter()
        .filter_map(|(name, pattern)| Regex::new(pattern).ok().map(|regex| (*name, regex)))
        .collect()
});

static PATTERNS: LazyLock<Mutex<HashMap<String, Option<Regex>>>> = LazyLock::new(Mutex::default);

fn pattern_matches(pattern: &str, text: &str) -> bool {
    let mut cache = PATTERNS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let regex = cache
        .entry(pattern.to_string())
        .or_insert_with(|| Regex::new(pattern).ok());

    regex.as_ref().is_some_and(|regex| regex.is_match(text))
}

// A hostname or a domain is compared in lower case: a zone is not two zones.
pub fn normalize(format: &str, value: &str) -> String {
    let trimmed = value.trim();

    match format {
        "domain" | "hostname" | "email" => trimmed.to_lowercase(),
        _ => trimmed.to_string(),
    }
}

pub fn matches_format(format: &str, value: &str) -> bool {
    let Some(regex) = FORMATS.get(format) else {
        return true;
    };

    let candidate = normalize(format, value);
    if !regex.is_match(&candidate) {
        return false;
    }

    if format != "port" {
        return true;
    }

    candidate
        .parse::<i64>()
        .is_ok_and(|port| (PORT_MIN..=PORT_MAX).contains(&port))
}

fn problem(
    module: &str,
    field: &FieldRule,
    code: &str,
    expected: impl Into<String>,
) -> Option<FieldProblem> {
    Some(FieldProblem {
        module: module.to_string(),
        field: field.key.clone(),
        code: code.to_string(),
        expected: expected.into(),
    })
}

fn string_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Number(number) => match number.as_f64() {
            Some(float) if float.fract() == 0.0 && float.abs() < 9e15 => {
                format!("{}", float as i64)
            }
            _ => number.to_string(),
        },
        other => other.to_string(),
    }
}

fn blank(value: &Value) -> bool {
    value.is_null() || string_of(value).trim().is_empty()
}

fn integer_of(value: &Value) -> Option<i64> {
    let float = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => text.trim().parse::<f64>().ok()?,
        _ => return None,
    };

    (float.fract() == 0.0).then_some(float as i64)
}

// A zero bound is absent, as the manifest serialises it, so the app and the agent read the same bounds.
fn bounds(min: i64, max: i64) -> String {
    match (min, max) {
        (0, max) => max.to_string(),
        (min, 0) => min.to_string(),
        (min, max) => format!("{min}–{max}"),
    }
}

fn non_blank(items: &[String]) -> Vec<String> {
    items
        .iter()
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

fn text_problem(module: &str, field: &FieldRule, raw: &str) -> Option<FieldProblem> {
    let length = raw.chars().count();

    if field.min_length > 0 && length < field.min_length {
        return problem(module, field, "min_length", field.min_length.to_string());
    }

    if field.max_length > 0 && length > field.max_length {
        return problem(module, field, "max_length", field.max_length.to_string());
    }

    if !field.format.is_empty() && !matches_format(&field.format, raw) {
        return problem(module, field, "format", field.format.clone());
    }

    if !field.pattern.is_empty() && !pattern_matches(&field.pattern, raw.trim()) {
        return problem(module, field, "pattern", field.pattern.clone());
    }

    None
}

fn option_problem(module: &str, field: &FieldRule, value: &Value) -> Option<FieldProblem> {
    if field.options.is_empty() || field.options.contains(&string_of(value)) {
        return None;
    }

    problem(module, field, "options", field.options.join(", "))
}

fn number_problem(module: &str, field: &FieldRule, value: &Value) -> Option<FieldProblem> {
    let Some(parsed) = integer_of(value) else {
        return problem(module, field, "type", "number");
    };

    if field.min != 0 && parsed < field.min {
        return problem(module, field, "min", bounds(field.min, field.max));
    }

    if field.max != 0 && parsed > field.max {
        return problem(module, field, "max", bounds(field.min, field.max));
    }

    text_problem(module, field, &parsed.to_string())
}

/// The secrets held for a field: their values, or only how many when the caller cannot see them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    Count(usize),
    Values(Vec<String>),
}

impl Held {
    fn items(&self) -> Vec<String> {
        match self {
            Self::Count(_) => Vec::new(),
            Self::Values(values) => non_blank(values),
        }
    }

    fn count(&self) -> usize {
        match self {
            Self::Count(count) => *count,
            Self::Values(values) => non_blank(values).len(),
        }
    }
}

fn secret_problem(module: &str, field: &FieldRule, held: &Held) -> Option<FieldProblem> {
    let Held::Values(values) = held else {
        return None;
    };

    values
        .iter()
        .any(|value| value.contains(['\r', '\n', '\0']))
        .then(|| problem(module, field, "pattern", SECRET_PATTERN))
        .flatten()
}

fn list_problem(
    module: &str,
    field: &FieldRule,
    value: &Value,
    held: &Held,
) -> Option<FieldProblem> {
    let least = if field.required {
        field.min.max(1)
    } else {
        field.min
    };

    let (count, items) = if field.items == "secret" {
        if let Some(wrong) = secret_problem(module, field, held) {
            return Some(wrong);
        }
        (held.count(), held.items())
    } else {
        let declared: Vec<String> = value
            .as_array()
            .map(|list| list.iter().map(string_of).collect())
            .unwrap_or_default();
        let items = non_blank(&declared);
        (items.len(), items)
    };

    if (count as i64) < least {
        return problem(module, field, "required", least.to_string());
    }

    if field.max > 0 && count as i64 > field.max {
        return problem(module, field, "max", field.max.to_string());
    }

    items
        .iter()
        .find_map(|item| text_problem(module, field, item))
}

fn versions_problem(module: &str, field: &FieldRule, value: &Value) -> Option<FieldProblem> {
    let declared: Vec<String> = match value {
        Value::Null => Vec::new(),
        Value::Array(list) => list.iter().map(string_of).collect(),
        _ => return problem(module, field, "type", "list"),
    };

    let items = non_blank(&declared);
    if items.is_empty() {
        return problem(module, field, "required", "1");
    }

    items
        .iter()
        .find_map(|item| option_problem(module, field, &Value::String(item.clone())))
}

/// `held` is what is kept for a secret field, or for each rank of a secret list.
pub fn validate_field(
    module: &str,
    field: &FieldRule,
    value: &Value,
    held: &Held,
) -> Option<FieldProblem> {
    match field.kind.as_str() {
        "version" => return option_problem(module, field, value),
        "versions" => return versions_problem(module, field, value),
        "boolean" => {
            return (!value.is_null() && !value.is_boolean())
                .then(|| problem(module, field, "type", "boolean"))
                .flatten();
        }
        "secret" => {
            if field.required && held.count() == 0 {
                return problem(module, field, "required", "");
            }
            return secret_problem(module, field, held);
        }
        "list" => return list_problem(module, field, value, held),
        _ => {}
    }

    if blank(value) {
        return field
            .required
            .then(|| problem(module, field, "required", ""))
            .flatten();
    }

    match field.kind.as_str() {
        "select" => option_problem(module, field, value),
        "number" => number_problem(module, field, value),
        _ => text_problem(module, field, string_of(value).trim()),
    }
}

pub fn resolved<'a>(field: &'a FieldRule, values: &'a serde_json::Map<String, Value>) -> &'a Value {
    match values.get(&field.key) {
        Some(value) if !value.is_null() => value,
        _ => &field.default,
    }
}

/// The catalogue's field, read as the rules validation applies; a field the rules cannot read has none.
pub fn rule_of(field: &Field) -> FieldRule {
    serde_json::to_value(field)
        .and_then(serde_json::from_value)
        .unwrap_or_default()
}

/// A module must read each text as it was judged; the caller's map is left untouched.
pub fn normalize_values(
    manifest: &Manifest,
    values: &serde_json::Map<String, Value>,
) -> serde_json::Map<String, Value> {
    let mut normalized = values.clone();

    for rule in manifest.fields.iter().map(rule_of) {
        let normal = |value: &Value| match value {
            Value::String(text) => Value::String(normalize(&rule.format, text)),
            other => other.clone(),
        };
        let replaced = match values.get(&rule.key) {
            Some(text @ Value::String(_)) if rule.kind == "text" => normal(text),
            Some(Value::Array(items)) if rule.kind == "list" && rule.items != "secret" => {
                Value::Array(items.iter().map(normal).collect())
            }
            _ => continue,
        };

        normalized.insert(rule.key.clone(), replaced);
    }

    normalized
}

#[derive(Default)]
pub struct ValidateOptions<'a> {
    /// `None` checks no connection; otherwise whether one of that kind is given.
    pub connected: Option<&'a dyn Fn(&str) -> bool>,
    pub skip_managed: bool,
    /// Installed without being configured: there is no answer yet to weigh.
    pub deferred: &'a [String],
}

/// A module's connection is checked before its fields: a domain for a tunnel with no account helps nobody.
pub fn validate_config(
    manifests: &[Manifest],
    selection: &[String],
    values: &serde_json::Map<String, Value>,
    held: &dyn Fn(&str, &str) -> Held,
    options: &ValidateOptions<'_>,
) -> Vec<FieldProblem> {
    let empty = serde_json::Map::new();
    let mut problems = Vec::new();

    for manifest in manifests {
        if !selection.contains(&manifest.id) || options.deferred.contains(&manifest.id) {
            continue;
        }

        if let (Some(connection), Some(connected)) = (manifest.connection, options.connected)
            && !connected(connection.as_str())
        {
            problems.push(FieldProblem {
                module: manifest.id.clone(),
                field: String::new(),
                code: "connection".to_owned(),
                expected: connection.as_str().to_owned(),
            });
            continue;
        }

        let module_values = values
            .get(&manifest.id)
            .and_then(Value::as_object)
            .unwrap_or(&empty);

        for field in &manifest.fields {
            let rule = rule_of(field);

            if options.skip_managed && rule.managed {
                continue;
            }

            let value = resolved(&rule, module_values);

            if let Some(wrong) =
                validate_field(&manifest.id, &rule, value, &held(&manifest.id, &rule.key))
            {
                problems.push(wrong);
            }
        }
    }

    problems
}
