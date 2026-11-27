use std::collections::HashMap;
use std::fmt;
use std::sync::{LazyLock, Mutex};

use gocompat::json::{self, Map, Number, Value};
use i18n::t;
use regex::Regex;
use serde::de::value::{MapAccessDeserializer, SeqAccessDeserializer};
use serde::de::{Deserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};

use crate::SCHEMA;

#[derive(Clone, Debug, PartialEq)]
pub struct ValidationError {
    pub path: String,
    pub reason: String,
    type_mismatch: bool,
}

impl ValidationError {
    fn new(path: &str, reason: String) -> Self {
        ValidationError { path: path.to_string(), reason, type_mismatch: false }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    Validation(ValidationError),
    Other(String),
}

impl Error {
    fn at(path: &str, reason: String) -> Self {
        Error::Validation(ValidationError::new(path, reason))
    }

    /// The reason alone, without the path that leads to it.
    pub fn reason(&self) -> String {
        match self {
            Error::Validation(validation) => validation.reason.clone(),
            Error::Other(text) => text.clone(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Validation(validation) if validation.path.is_empty() => f.write_str(&validation.reason),
            Error::Validation(validation) => f.write_str(&t!("validate.path.reason", &validation.path, &validation.reason)),
            Error::Other(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Schema {
    #[serde(rename = "$ref")]
    reference: String,
    #[serde(rename = "type")]
    types: TypeSet,
    properties: Properties,
    required: Vec<String>,
    #[serde(rename = "additionalProperties")]
    additional_properties: Option<SchemaOrBool>,
    #[serde(rename = "propertyNames")]
    property_names: Option<Box<Schema>>,
    #[serde(rename = "enum")]
    enumeration: Vec<Value>,
    #[serde(rename = "const", deserialize_with = "present")]
    constant: Option<Value>,
    #[serde(rename = "anyOf")]
    any_of: Vec<Schema>,
    #[serde(rename = "oneOf")]
    one_of: Vec<Schema>,
    items: Option<SchemaOrBool>,
    #[serde(rename = "prefixItems")]
    prefix_items: Vec<Schema>,
    minimum: Option<f64>,
    #[serde(rename = "exclusiveMinimum")]
    exclusive_minimum: Option<f64>,
    maximum: Option<f64>,
    #[serde(rename = "minLength")]
    min_length: Option<usize>,
    pattern: String,
    #[serde(rename = "minItems")]
    min_items: Option<usize>,
    #[serde(rename = "maxItems")]
    max_items: Option<usize>,
}

// A `"const": null` is a constraint, not an absence: Go keeps its raw bytes.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

#[derive(Default)]
struct TypeSet(Vec<String>);

// Visitors rather than untagged enums: arbitrary_precision numbers do not survive serde's buffering.
impl<'de> Deserialize<'de> for TypeSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OneOrMany;

        impl<'de> Visitor<'de> for OneOrMany {
            type Value = TypeSet;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a type or a list of types")
            }

            fn visit_str<E: serde::de::Error>(self, single: &str) -> Result<TypeSet, E> {
                Ok(TypeSet(vec![single.to_string()]))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<TypeSet, A::Error> {
                Vec::deserialize(SeqAccessDeserializer::new(seq)).map(TypeSet)
            }
        }

        deserializer.deserialize_any(OneOrMany)
    }
}

/// Declared order matters: the first failing property is the one reported.
#[derive(Default)]
struct Properties(Vec<(String, Schema)>);

impl Properties {
    fn get(&self, key: &str) -> Option<&Schema> {
        self.0.iter().find(|(name, _)| name == key).map(|(_, schema)| schema)
    }
}

impl<'de> Deserialize<'de> for Properties {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Ordered;

        impl<'de> Visitor<'de> for Ordered {
            type Value = Properties;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object of schemas")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Properties, A::Error> {
                let mut properties = Vec::new();

                while let Some((key, schema)) = map.next_entry::<String, Schema>()? {
                    properties.retain(|(name, _): &(String, Schema)| name != &key);
                    properties.push((key, schema));
                }

                Ok(Properties(properties))
            }
        }

        deserializer.deserialize_map(Ordered)
    }
}

enum SchemaOrBool {
    Allowed(bool),
    Schema(Box<Schema>),
}

impl<'de> Deserialize<'de> for SchemaOrBool {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Either;

        impl<'de> Visitor<'de> for Either {
            type Value = SchemaOrBool;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a boolean or a schema")
            }

            fn visit_bool<E: serde::de::Error>(self, allowed: bool) -> Result<SchemaOrBool, E> {
                Ok(SchemaOrBool::Allowed(allowed))
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<SchemaOrBool, A::Error> {
                Schema::deserialize(MapAccessDeserializer::new(map)).map(|schema| SchemaOrBool::Schema(Box::new(schema)))
            }
        }

        deserializer.deserialize_any(Either)
    }
}

#[derive(Deserialize)]
struct Definitions {
    #[serde(rename = "$defs")]
    defs: HashMap<String, Schema>,
}

static DEFINITIONS: LazyLock<HashMap<String, Schema>> = LazyLock::new(|| match json::unmarshal::<Definitions>(SCHEMA) {
    Ok(definitions) => definitions.defs,
    Err(error) => panic!("contract: schema.json definitions are unreadable: {error}"),
});

static PATTERNS: LazyLock<Mutex<HashMap<String, Regex>>> = LazyLock::new(Mutex::default);

/// `contract.Decode`: one JSON value, numbers kept as written.
pub fn decode(data: &[u8]) -> Result<Value, String> {
    json::decode(data).map_err(|error| match error {
        json::DecodeError::TrailingData => t!("validate.trailing_data"),
        json::DecodeError::Syntax(syntax) => syntax.to_string(),
    })
}

pub fn validate(definition: &str, value: &Value) -> Result<(), Error> {
    validate_schema(definition_schema(definition)?, value, "")
}

/// Validates what a Rust value encodes to, as Go's ValidateValue does through json.Marshal.
pub fn validate_value<T: Serialize + ?Sized>(definition: &str, value: &T) -> Result<(), Error> {
    validate(definition, &json::to_value(value))
}

fn definition_schema(name: &str) -> Result<&'static Schema, Error> {
    DEFINITIONS.get(name).ok_or_else(|| Error::at("", t!("validate.definition.unknown", name)))
}

fn validate_schema(schema: &Schema, value: &Value, path: &str) -> Result<(), Error> {
    if !schema.reference.is_empty() {
        let Some(name) = schema.reference.strip_prefix("#/$defs/") else {
            return Err(Error::at(path, t!("validate.ref.unsupported", &schema.reference)));
        };

        return validate_schema(definition_schema(name)?, value, path);
    }

    if !schema.types.0.is_empty() && !schema.types.0.iter().any(|kind| matches_type(kind, value)) {
        return Err(Error::Validation(ValidationError {
            path: path.to_string(),
            reason: t!("validate.type", describe_types(&schema.types.0)),
            type_mismatch: true,
        }));
    }

    if let Some(constant) = &schema.constant
        && constant != value
    {
        return Err(Error::at(path, t!("validate.const", raw(constant))));
    }

    if !schema.enumeration.is_empty() && !schema.enumeration.contains(value) {
        let labels: Vec<String> = schema.enumeration.iter().map(|item| raw(item).trim_matches('"').to_string()).collect();

        return Err(Error::at(path, t!("validate.enum", labels.join(", "))));
    }

    if !schema.any_of.is_empty() {
        check_any_of(&schema.any_of, value, path)?;
    }

    if !schema.one_of.is_empty() {
        check_one_of(&schema.one_of, value, path)?;
    }

    match value {
        Value::Object(object) => validate_object(schema, object, path),
        Value::Array(items) => validate_array(schema, items, path),
        Value::String(text) => validate_string(schema, text, path),
        Value::Number(number) => validate_number(schema, number, path),
        _ => Ok(()),
    }
}

fn raw(value: &Value) -> String {
    gocompat::utf8::lossy_string(json::marshal(value))
}

fn describe_types(types: &[String]) -> String {
    let names: Vec<String> = types.iter().map(|kind| type_label(kind)).collect();

    names.join(&format!(" {} ", t!("validate.type.or")))
}

fn type_label(kind: &str) -> String {
    match kind {
        "object" | "array" | "string" | "boolean" | "number" | "integer" | "null" => t!(&format!("validate.type.{kind}")),
        _ => kind.to_string(),
    }
}

fn matches_type(kind: &str, value: &Value) -> bool {
    match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "number" => value.is_number(),
        "integer" => matches!(value, Value::Number(number) if is_integer(number)),
        _ => false,
    }
}

fn is_integer(number: &Number) -> bool {
    let text = number.to_string();

    if text.parse::<i64>().is_ok() {
        return true;
    }

    text.parse::<f64>().is_ok_and(|float| float.is_finite() && float == float.trunc())
}

fn check_any_of(branches: &[Schema], value: &Value, path: &str) -> Result<(), Error> {
    let mut failures = Vec::new();

    for branch in branches {
        match validate_schema(branch, value, path) {
            Ok(()) => return Ok(()),
            Err(error) => failures.push(error),
        }
    }

    Err(most_relevant(failures))
}

fn check_one_of(branches: &[Schema], value: &Value, path: &str) -> Result<(), Error> {
    let mut failures = Vec::new();
    let mut discriminated = Vec::new();
    let mut matches = 0;

    for branch in branches {
        let Err(error) = validate_schema(branch, value, path) else {
            matches += 1;
            continue;
        };

        if discriminator_matches(branch, value) {
            discriminated.push(error.clone());
        }

        failures.push(error);
    }

    match matches {
        1 => Ok(()),
        0 if !discriminated.is_empty() => Err(most_relevant(discriminated)),
        0 => Err(most_relevant(failures)),
        _ => Err(Error::at(path, t!("validate.oneof.ambiguous"))),
    }
}

// In a discriminated oneOf, the branch whose const matches names the real mistake, whatever its path length.
fn discriminator_matches(schema: &Schema, value: &Value) -> bool {
    let Value::Object(object) = value else {
        return false;
    };

    let mut matched = false;

    for (key, property) in &schema.properties.0 {
        let Some(constant) = &property.constant else {
            continue;
        };

        if object.get(key) != Some(constant) {
            return false;
        }

        matched = true;
    }

    matched
}

fn most_relevant(failures: Vec<Error>) -> Error {
    let mut best: Option<ValidationError> = None;

    for failure in failures {
        let candidate = match failure {
            Error::Validation(candidate) => candidate,
            other => return other,
        };

        if best.as_ref().is_none_or(|best| more_relevant(&candidate, best)) {
            best = Some(candidate);
        }
    }

    best.map(Error::Validation).unwrap_or_else(|| Error::Other(String::new()))
}

// At equal depth, the branch that got past its type check usually names the real mistake.
fn more_relevant(candidate: &ValidationError, best: &ValidationError) -> bool {
    if candidate.path.len() != best.path.len() {
        return candidate.path.len() > best.path.len();
    }

    best.type_mismatch && !candidate.type_mismatch
}

fn validate_object(schema: &Schema, object: &Map<String, Value>, path: &str) -> Result<(), Error> {
    for key in &schema.required {
        if !object.contains_key(key) {
            return Err(Error::at(&child_path(path, key), t!("validate.field.required")));
        }
    }

    for key in ordered_keys(schema, object) {
        let value = &object[key];
        let child = child_path(path, key);

        if let Some(names) = &schema.property_names
            && let Err(error) = validate_schema(names, &Value::String(key.clone()), &child)
        {
            return Err(Error::at(&child, t!("validate.field.name.invalid", error.reason())));
        }

        if let Some(property) = schema.properties.get(key) {
            validate_schema(property, value, &child)?;
            continue;
        }

        match &schema.additional_properties {
            None | Some(SchemaOrBool::Allowed(true)) => {}
            Some(SchemaOrBool::Allowed(false)) => return Err(Error::at(&child, t!("validate.field.unknown"))),
            Some(SchemaOrBool::Schema(additional)) => validate_schema(additional, value, &child)?,
        }
    }

    Ok(())
}

fn ordered_keys<'a>(schema: &Schema, object: &'a Map<String, Value>) -> Vec<&'a String> {
    let mut ordered: Vec<&String> =
        schema.properties.0.iter().filter_map(|(name, _)| object.get_key_value(name).map(|(key, _)| key)).collect();

    let rest: Vec<&String> = object.keys().filter(|key| schema.properties.get(key).is_none()).collect();
    ordered.extend(rest);

    ordered
}

fn validate_array(schema: &Schema, items: &[Value], path: &str) -> Result<(), Error> {
    if let Some(least) = schema.min_items
        && items.len() < least
    {
        return Err(Error::at(path, i18n::count(least as i64, "validate.array.min_items.one", "validate.array.min_items.many")));
    }

    if let Some(most) = schema.max_items
        && items.len() > most
    {
        return Err(Error::at(path, i18n::count(most as i64, "validate.array.max_items.one", "validate.array.max_items.many")));
    }

    for (index, item) in items.iter().enumerate() {
        let child = child_path(path, &index.to_string());

        if let Some(prefix) = schema.prefix_items.get(index) {
            validate_schema(prefix, item, &child)?;
            continue;
        }

        match &schema.items {
            None => {}
            Some(SchemaOrBool::Allowed(false)) => return Err(Error::at(&child, t!("validate.array.item.extra"))),
            Some(SchemaOrBool::Allowed(true)) => validate_schema(&Schema::default(), item, &child)?,
            Some(SchemaOrBool::Schema(each)) => validate_schema(each, item, &child)?,
        }
    }

    Ok(())
}

fn validate_string(schema: &Schema, value: &str, path: &str) -> Result<(), Error> {
    if let Some(least) = schema.min_length
        && value.chars().count() < least
    {
        return Err(Error::at(path, i18n::count(least as i64, "validate.string.min_length.one", "validate.string.min_length.many")));
    }

    if !schema.pattern.is_empty() && !matches_pattern(&schema.pattern, value)? {
        return Err(Error::at(path, t!("validate.string.pattern", &schema.pattern)));
    }

    Ok(())
}

fn matches_pattern(pattern: &str, value: &str) -> Result<bool, Error> {
    let mut cache = PATTERNS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

    if let Some(compiled) = cache.get(pattern) {
        return Ok(compiled.is_match(value));
    }

    let compiled = gocompat::regex::compile(pattern)
        .map_err(|error| Error::Other(format!("contract: pattern {}: {error}", gocompat::fmt::quote(pattern))))?;
    let matched = compiled.is_match(value);
    cache.insert(pattern.to_string(), compiled);

    Ok(matched)
}

fn validate_number(schema: &Schema, number: &Number, path: &str) -> Result<(), Error> {
    let value = match number.to_string().parse::<f64>() {
        Ok(value) if value.is_finite() => value,
        _ => return Err(Error::at(path, t!("validate.number.unreadable"))),
    };

    if let Some(minimum) = schema.minimum
        && value < minimum
    {
        return Err(Error::at(path, t!("validate.number.minimum", format_number(minimum))));
    }

    if let Some(exclusive) = schema.exclusive_minimum
        && value <= exclusive
    {
        return Err(Error::at(path, t!("validate.number.exclusive_minimum", format_number(exclusive))));
    }

    if let Some(maximum) = schema.maximum
        && value > maximum
    {
        return Err(Error::at(path, t!("validate.number.maximum", format_number(maximum))));
    }

    Ok(())
}

fn child_path(path: &str, key: &str) -> String {
    format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"))
}

fn format_number(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e15 {
        return (value as i64).to_string();
    }

    gocompat::fmt::sprintf("%v", &[value.into()])
}

#[cfg(test)]
mod tests;
