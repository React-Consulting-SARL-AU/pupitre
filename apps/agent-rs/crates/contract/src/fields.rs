use std::collections::{BTreeMap, HashMap};
use std::sync::{LazyLock, Mutex};

use gocompat::json::{Value, is_zero};
use i18n::t;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::{
    FIELD_BOOLEAN, FIELD_FORMATS, FIELD_LIST, FIELD_NUMBER, FIELD_SECRET, FIELD_SELECT, FIELD_TEXT, FIELD_VERSION, FIELD_VERSIONS,
    FORMAT_DOMAIN, FORMAT_EMAIL, FORMAT_HOSTNAME, FORMAT_PORT, Field, ITEMS_SECRET, Manifest,
};

pub const PROBLEM_REQUIRED: &str = "required";
pub const PROBLEM_TYPE: &str = "type";
pub const PROBLEM_MIN: &str = "min";
pub const PROBLEM_MAX: &str = "max";
pub const PROBLEM_MIN_LENGTH: &str = "min_length";
pub const PROBLEM_MAX_LENGTH: &str = "max_length";
pub const PROBLEM_OPTIONS: &str = "options";
pub const PROBLEM_FORMAT: &str = "format";
pub const PROBLEM_PATTERN: &str = "pattern";
pub const PROBLEM_CONNECTION: &str = "connection";

/// Field is empty when the problem is the module's own, such as a connection nobody has given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldProblem {
    pub module: String,
    pub field: String,
    pub code: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub expected: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub message: String,
}

const PORT_MIN: i64 = 1;
const PORT_MAX: i64 = 65535;

/// A line break or a nul would end the configuration line a secret is written into and start another.
pub const SECRET_PATTERN: &str = r"^[^\r\n\x00]*$";

static FORMAT_PATTERNS: LazyLock<BTreeMap<String, Regex>> = LazyLock::new(|| {
    FIELD_FORMATS
        .iter()
        .map(|(name, pattern)| match gocompat::regex::compile(pattern) {
            Ok(compiled) => (name.clone(), compiled),
            Err(error) => panic!("contract: format {name} is not a valid expression: {error}"),
        })
        .collect()
});

static PATTERN_CACHE: LazyLock<Mutex<HashMap<String, Regex>>> = LazyLock::new(Mutex::default);

fn compiled(pattern: &str) -> Option<Regex> {
    let mut cache = PATTERN_CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

    if let Some(held) = cache.get(pattern) {
        return Some(held.clone());
    }

    let expression = gocompat::regex::compile(pattern).ok()?;
    cache.insert(pattern.to_string(), expression.clone());

    Some(expression)
}

/// A hostname or a domain is compared in lower case: a zone is not two zones.
pub fn normalize(format: &str, value: &str) -> String {
    let trimmed = value.trim();

    match format {
        FORMAT_DOMAIN | FORMAT_HOSTNAME | FORMAT_EMAIL => trimmed.to_lowercase(),
        _ => trimmed.to_string(),
    }
}

pub fn matches_format(format: &str, value: &str) -> bool {
    let Some(expression) = FORMAT_PATTERNS.get(format) else {
        return true;
    };

    let candidate = normalize(format, value);
    if !expression.is_match(&candidate) {
        return false;
    }

    if format != FORMAT_PORT {
        return true;
    }

    candidate.parse::<i64>().is_ok_and(|port| (PORT_MIN..=PORT_MAX).contains(&port))
}

fn problem_of(module: &str, key: &str, code: &str, expected: &str) -> FieldProblem {
    FieldProblem {
        module: module.to_string(),
        field: key.to_string(),
        code: code.to_string(),
        expected: expected.to_string(),
        message: problem_message(code, expected),
    }
}

fn problem_message(code: &str, expected: &str) -> String {
    match code {
        PROBLEM_REQUIRED => t!("field.problem.required"),
        PROBLEM_TYPE => t!("field.problem.type", expected),
        PROBLEM_MIN => t!("field.problem.min", expected),
        PROBLEM_MAX => t!("field.problem.max", expected),
        PROBLEM_MIN_LENGTH => t!("field.problem.minLength", expected),
        PROBLEM_MAX_LENGTH => t!("field.problem.maxLength", expected),
        PROBLEM_OPTIONS => t!("field.problem.options", expected),
        PROBLEM_FORMAT => t!(&format!("field.problem.format.{expected}"), expected),
        PROBLEM_PATTERN => t!("field.problem.pattern"),
        PROBLEM_CONNECTION => t!("field.problem.connection", expected),
        _ => code.to_string(),
    }
}

fn blank(value: &Value) -> bool {
    value.is_null() || string_of(value).trim().is_empty()
}

/// fmt.Sprint of a decoded JSON value, numbers as written.
pub fn string_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => String::new(),
        Value::Array(items) => format!("[{}]", items.iter().map(string_of).collect::<Vec<_>>().join(" ")),
        Value::Object(object) => {
            format!("map[{}]", object.iter().map(|(key, item)| format!("{key}:{}", string_of(item))).collect::<Vec<_>>().join(" "))
        }
    }
}

fn integer_of(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.to_string().parse::<i64>().ok(),
        Value::String(text) => {
            let parsed = text.trim().parse::<f64>().ok()?;

            (parsed.is_finite() && parsed == parsed.trunc()).then_some(parsed as i64)
        }
        _ => None,
    }
}

// A zero bound is absent, as the manifest serialises it, so the app and the agent read the same bounds.
fn bounds(min: i64, max: i64) -> String {
    match (min, max) {
        (0, max) => max.to_string(),
        (min, 0) => min.to_string(),
        (min, max) => format!("{min}–{max}"),
    }
}

fn text_problem(module: &str, field: &Field, raw: &str) -> Option<FieldProblem> {
    let length = raw.chars().count() as i64;

    if field.min_length > 0 && length < field.min_length {
        return Some(problem_of(module, &field.key, PROBLEM_MIN_LENGTH, &field.min_length.to_string()));
    }

    if field.max_length > 0 && length > field.max_length {
        return Some(problem_of(module, &field.key, PROBLEM_MAX_LENGTH, &field.max_length.to_string()));
    }

    if !field.format.is_empty() && !matches_format(&field.format, raw) {
        return Some(problem_of(module, &field.key, PROBLEM_FORMAT, &field.format));
    }

    if !field.pattern.is_empty() && !compiled(&field.pattern).is_some_and(|expression| expression.is_match(raw.trim())) {
        return Some(problem_of(module, &field.key, PROBLEM_PATTERN, &field.pattern));
    }

    None
}

fn option_problem(module: &str, field: &Field, candidate: &str) -> Option<FieldProblem> {
    let options = field.options.as_deref().unwrap_or_default();

    if options.is_empty() || options.iter().any(|option| option == candidate) {
        return None;
    }

    Some(problem_of(module, &field.key, PROBLEM_OPTIONS, &options.join(", ")))
}

fn number_problem(module: &str, field: &Field, value: &Value) -> Option<FieldProblem> {
    let Some(parsed) = integer_of(value) else {
        return Some(problem_of(module, &field.key, PROBLEM_TYPE, "number"));
    };

    if field.min != 0 && parsed < field.min {
        return Some(problem_of(module, &field.key, PROBLEM_MIN, &bounds(field.min, field.max)));
    }

    if field.max != 0 && parsed > field.max {
        return Some(problem_of(module, &field.key, PROBLEM_MAX, &bounds(field.min, field.max)));
    }

    text_problem(module, field, &parsed.to_string())
}

fn list_problem(module: &str, field: &Field, value: &Value, held: &dyn Fn(&str, &str) -> Vec<String>) -> Option<FieldProblem> {
    let least = if field.required { field.min.max(1) } else { field.min };

    let items = if field.items == ITEMS_SECRET {
        let secrets = held(module, &field.key);

        if let Some(wrong) = secret_problem(module, field, &secrets) {
            return Some(wrong);
        }

        non_blank(&secrets)
    } else if let Value::Array(declared) = value {
        non_blank(&declared.iter().map(string_of).collect::<Vec<_>>())
    } else {
        Vec::new()
    };

    if (items.len() as i64) < least {
        return Some(problem_of(module, &field.key, PROBLEM_REQUIRED, &least.to_string()));
    }

    if field.max > 0 && items.len() as i64 > field.max {
        return Some(problem_of(module, &field.key, PROBLEM_MAX, &field.max.to_string()));
    }

    items.iter().find_map(|item| text_problem(module, field, item))
}

fn versions_problem(module: &str, field: &Field, value: &Value) -> Option<FieldProblem> {
    let items = match value {
        Value::Null => Vec::new(),
        Value::Array(declared) => declared.iter().map(string_of).collect(),
        _ => return Some(problem_of(module, &field.key, PROBLEM_TYPE, "list")),
    };

    let items = non_blank(&items);
    if items.is_empty() {
        return Some(problem_of(module, &field.key, PROBLEM_REQUIRED, "1"));
    }

    items.iter().find_map(|item| option_problem(module, field, item))
}

fn secret_problem(module: &str, field: &Field, values: &[String]) -> Option<FieldProblem> {
    values.iter().any(|value| value.contains(['\r', '\n', '\0'])).then(|| problem_of(module, &field.key, PROBLEM_PATTERN, SECRET_PATTERN))
}

fn non_blank(items: &[String]) -> Vec<String> {
    items.iter().map(|item| item.trim()).filter(|item| !item.is_empty()).map(str::to_string).collect()
}

/// One value for a secret field, or every rank of a secret list.
pub type SecretsHeld<'a> = &'a dyn Fn(&str, &str) -> Vec<String>;

/// Mirrors packages/shared/src/catalog/validate.ts; fields.fixtures.json holds both sides to the same verdicts.
pub fn validate_field(module: &str, field: &Field, value: &Value, held: SecretsHeld) -> Option<FieldProblem> {
    match field.kind.as_str() {
        FIELD_VERSION => return option_problem(module, field, &string_of(value)),
        FIELD_VERSIONS => return versions_problem(module, field, value),
        FIELD_BOOLEAN => {
            return (!value.is_null() && !value.is_boolean()).then(|| problem_of(module, &field.key, PROBLEM_TYPE, "boolean"));
        }
        FIELD_SECRET => {
            let secrets = held(module, &field.key);

            if field.required && non_blank(&secrets).is_empty() {
                return Some(problem_of(module, &field.key, PROBLEM_REQUIRED, ""));
            }

            return secret_problem(module, field, &secrets);
        }
        FIELD_LIST => return list_problem(module, field, value, held),
        _ => {}
    }

    if blank(value) {
        return field.required.then(|| problem_of(module, &field.key, PROBLEM_REQUIRED, ""));
    }

    match field.kind.as_str() {
        FIELD_SELECT => option_problem(module, field, &string_of(value)),
        FIELD_NUMBER => number_problem(module, field, value),
        _ => text_problem(module, field, string_of(value).trim()),
    }
}

pub fn resolved(field: &Field, values: &BTreeMap<String, Value>) -> Value {
    match values.get(&field.key) {
        Some(value) if !value.is_null() => value.clone(),
        _ => field.default.clone().unwrap_or(Value::Null),
    }
}

/// A module must read each text as it was judged; the caller's map is left untouched.
pub fn normalize_values(manifest: &Manifest, values: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    let mut normalized = values.clone();

    for field in &manifest.fields {
        match values.get(&field.key) {
            Some(Value::String(text)) if field.kind == FIELD_TEXT => {
                normalized.insert(field.key.clone(), Value::String(normalize(&field.format, text)));
            }
            Some(Value::Array(items)) if field.kind == FIELD_LIST && field.items != ITEMS_SECRET => {
                let items = items
                    .iter()
                    .map(|item| match item {
                        Value::String(text) => Value::String(normalize(&field.format, text)),
                        other => other.clone(),
                    })
                    .collect();

                normalized.insert(field.key.clone(), Value::Array(items));
            }
            _ => {}
        }
    }

    normalized
}

pub fn validate_module(manifest: &Manifest, values: &BTreeMap<String, Value>, held: SecretsHeld) -> Vec<FieldProblem> {
    manifest.fields.iter().filter_map(|field| validate_field(&manifest.id, field, &resolved(field, values), held)).collect()
}

#[cfg(test)]
mod tests;
