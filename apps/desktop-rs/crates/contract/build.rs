use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use serde_json::{Map, Value};

const SCHEMA: &str = "../../../agent/internal/contract/schema.json";
const TIMEOUTS: &str = "../../../../packages/shared/src/agent-protocol/timeouts.ts";
const PLANS: &str = "../../../../packages/shared/src/plans/index.ts";
const BACKUP: &str = "../../../../packages/shared/src/backup/index.ts";

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "static", "struct", "super", "trait", "true", "type", "unsafe", "use",
    "where", "while", "yield", "box", "final", "override", "priv", "virtual", "macro", "abstract",
    "become", "do", "typeof", "unsized", "try", "gen",
];

const DERIVE: &str = "#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]\n";

const ENUM_DERIVE: &str = "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]\n";

/// Inline shapes the schema repeats get one type, named here when the screens use it.
const CURATED: &[(&str, &str)] = &[
    ("ProjectProcessesItem", "Process"),
    ("ProjectProcessesItemPkgmgr", "Pkgmgr"),
    ("ProjectProcessesItemState", "ProcessState"),
    ("ProjectProcessesItemRoutesItem", "Route"),
    ("SnapshotResultMachine", "Machine"),
    ("SnapshotResultMachineSudo", "SudoRule"),
    ("SnapshotResultServicesItem", "Service"),
    ("SnapshotResultServicesItemState", "ServiceState"),
    ("SnapshotResultSessionsItem", "Session"),
    ("SnapshotResultSessionsItemKind", "SessionKind"),
    ("HelloResultLicense", "License"),
    ("ConfigRevisionState", "ConfigState"),
    ("ProjectDownParams", "ProjectTarget"),
    ("ProjectDownResult", "ActionResult"),
    ("ProjectDownResultProjectsItem", "ProjectTargetState"),
    ("ProjectBranchesParams", "ProjectName"),
    ("ProjectListResult", "ProjectsList"),
];

/// The schema inlines a shape wherever it is used: one type per distinct shape, under its best name.
struct Generator {
    names: BTreeSet<String>,
    out: String,
    hints: BTreeMap<String, BTreeSet<String>>,
    chosen: BTreeMap<String, String>,
    emitted: BTreeSet<String>,
}

fn strip(node: &Value) -> Value {
    match node {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| !matches!(key.as_str(), "description" | "title" | "examples"))
                .map(|(key, value)| (key.clone(), strip(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(strip).collect()),
        other => other.clone(),
    }
}

fn shape_key(node: &Value, tag: Option<&str>) -> String {
    format!("{}|{}", tag.unwrap_or_default(), strip(node))
}

fn integer(node: &Value) -> &'static str {
    let minimum = node.get("minimum").and_then(Value::as_f64);
    let maximum = node.get("maximum").and_then(Value::as_f64);

    match (minimum, maximum) {
        (Some(min), Some(max)) if min >= 0.0 && max <= f64::from(u16::MAX) => "u16",
        (Some(min), Some(max)) if min >= 0.0 && max <= f64::from(u32::MAX) => "u32",
        (Some(min), _) if min >= 0.0 => "u64",
        _ => "i64",
    }
}

fn pascal(text: &str) -> String {
    let mut name = String::new();
    let mut upper = true;

    for character in text.chars() {
        if character.is_ascii_alphanumeric() {
            if upper {
                name.extend(character.to_uppercase());
            } else {
                name.push(character);
            }
            upper = false;
        } else {
            upper = true;
        }
    }

    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        name.insert(0, 'V');
    }

    name
}

fn field_ident(name: &str) -> String {
    let mut ident = String::new();

    for (index, character) in name.chars().enumerate() {
        if character.is_ascii_uppercase() {
            if index > 0 {
                ident.push('_');
            }
            ident.push(character.to_ascii_lowercase());
        } else if character.is_ascii_alphanumeric() || character == '_' {
            ident.push(character);
        } else {
            ident.push('_');
        }
    }

    if ident.is_empty() || ident.starts_with(|c: char| c.is_ascii_digit()) {
        ident.insert(0, 'f');
    }

    if KEYWORDS.contains(&ident.as_str()) {
        ident.insert_str(0, "r#");
    }

    ident
}

fn rename(ident: &str, wire: &str) -> String {
    if ident.trim_start_matches("r#") == wire {
        String::new()
    } else {
        format!("    #[serde(rename = {wire:?})]\n")
    }
}

fn is_null(node: &Value) -> bool {
    node.get("type").and_then(Value::as_str) == Some("null")
}

impl Generator {
    /// The type's name, and whether it was already written by an earlier occurrence of the same shape.
    fn begin(&mut self, key: String, hint: &str) -> (String, bool) {
        self.hints
            .entry(key.clone())
            .or_default()
            .insert(hint.to_string());

        let Some(name) = self.chosen.get(&key).cloned() else {
            return (hint.to_string(), false);
        };
        let done = !self.emitted.insert(key);

        (name, done)
    }

    /// Curated first, then a definition's own name, then the shortest path that reaches the shape.
    fn choose(&mut self, definitions: &BTreeSet<String>) {
        let curated: BTreeMap<&str, &str> = CURATED.iter().copied().collect();
        let mut ranked: Vec<(String, String)> = self
            .hints
            .iter()
            .map(|(key, hints)| {
                let preferred = hints
                    .iter()
                    .find_map(|hint| curated.get(hint.as_str()).map(|name| (*name).to_string()))
                    .or_else(|| {
                        hints
                            .iter()
                            .find(|hint| definitions.contains(*hint))
                            .cloned()
                    })
                    .or_else(|| {
                        hints
                            .iter()
                            .min_by_key(|hint| (hint.len(), (*hint).clone()))
                            .cloned()
                    })
                    .unwrap_or_default();
                (key.clone(), preferred)
            })
            .collect();

        ranked.sort_by_key(|(_, name)| (!definitions.contains(name), name.len(), name.clone()));

        for (key, wanted) in ranked {
            let own = &self.hints[&key];
            let mut name = wanted.clone();
            let mut counter = 2;

            while self.names.contains(&name)
                || (definitions.contains(&name) && !own.contains(&name))
            {
                name = format!("{wanted}{counter}");
                counter += 1;
            }
            self.names.insert(name.clone());
            self.chosen.insert(key, name);
        }

        self.out.clear();
        self.emitted.clear();
    }

    fn ty(&mut self, node: &Value, hint: &str) -> String {
        if let Some(reference) = node.get("$ref").and_then(Value::as_str) {
            return reference.trim_start_matches("#/$defs/").to_string();
        }

        if let Some(options) = node.get("anyOf").or_else(|| node.get("oneOf")) {
            return self.union(options.as_array().map_or(&[][..], Vec::as_slice), hint);
        }

        match node.get("type") {
            Some(Value::Array(types)) => {
                let inner: Vec<&Value> = types
                    .iter()
                    .filter(|t| t.as_str() != Some("null"))
                    .collect();
                let base = match inner.first().and_then(|t| t.as_str()) {
                    Some(kind) => self.scalar(kind, node, hint),
                    None => "()".to_string(),
                };
                format!("Option<{base}>")
            }
            Some(Value::String(kind)) => self.scalar(kind, node, hint),
            _ => "serde_json::Value".to_string(),
        }
    }

    fn scalar(&mut self, kind: &str, node: &Value, hint: &str) -> String {
        match kind {
            "string" => match node.get("enum").and_then(Value::as_array) {
                Some(values) => self.string_enum(node, values, hint),
                None => "String".to_string(),
            },
            "integer" => integer(node).to_string(),
            "number" if node.get("const").is_some_and(Value::is_u64) => "u64".to_string(),
            "number" => "f64".to_string(),
            "boolean" => match node.get("const").and_then(Value::as_bool) {
                Some(true) => "True".to_string(),
                Some(false) => "False".to_string(),
                None => "bool".to_string(),
            },
            "null" => "()".to_string(),
            "array" => self.array(node, hint),
            "object" => self.object(node, hint),
            _ => "serde_json::Value".to_string(),
        }
    }

    fn array(&mut self, node: &Value, hint: &str) -> String {
        if let Some(prefix) = node.get("prefixItems").and_then(Value::as_array) {
            let parts: Vec<String> = prefix
                .iter()
                .enumerate()
                .map(|(index, item)| self.ty(item, &format!("{hint}{index}")))
                .collect();
            return format!("({},)", parts.join(", "));
        }

        match node.get("items") {
            Some(items @ Value::Object(_)) => {
                format!("Vec<{}>", self.ty(items, &format!("{hint}Item")))
            }
            _ => "Vec<serde_json::Value>".to_string(),
        }
    }

    fn string_enum(&mut self, node: &Value, values: &[Value], hint: &str) -> String {
        let (name, done) = self.begin(shape_key(node, None), hint);
        if done {
            return name;
        }

        let mut body = format!("{ENUM_DERIVE}pub enum {name} {{\n");
        let mut wire = format!(
            "impl {name} {{\n    pub fn as_str(self) -> &'static str {{\n        match self {{\n"
        );
        let mut variants = BTreeSet::new();

        for value in values.iter().filter_map(Value::as_str) {
            let mut variant = pascal(value);
            while variants.contains(&variant) {
                variant.push('_');
            }
            variants.insert(variant.clone());
            let _ = write!(body, "    #[serde(rename = {value:?})]\n    {variant},\n");
            let _ = writeln!(wire, "            Self::{variant} => {value:?},");
        }
        body.push_str("}\n\n");
        wire.push_str("        }\n    }\n}\n\n");
        self.out.push_str(&body);
        self.out.push_str(&wire);

        name
    }

    fn object(&mut self, node: &Value, hint: &str) -> String {
        let properties = node.get("properties").and_then(Value::as_object);
        let extra = node.get("additionalProperties");

        let Some(properties) = properties else {
            return match extra {
                Some(Value::Bool(false)) => self.fields(&Map::new(), node, hint, None),
                Some(schema @ Value::Object(_)) => format!(
                    "std::collections::BTreeMap<String, {}>",
                    self.ty(schema, &format!("{hint}Value"))
                ),
                _ => "serde_json::Map<String, serde_json::Value>".to_string(),
            };
        };

        self.fields(properties, node, hint, None)
    }

    fn fields(
        &mut self,
        properties: &Map<String, Value>,
        node: &Value,
        hint: &str,
        tag: Option<&str>,
    ) -> String {
        let (name, done) = self.begin(shape_key(node, tag), hint);
        if done {
            return name;
        }

        let required: Vec<&str> = node
            .get("required")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut body = String::new();

        for (wire, schema) in properties {
            if Some(wire.as_str()) == tag {
                continue;
            }

            let ident = field_ident(wire);
            let mut ty = self.ty(schema, &format!("{hint}{}", pascal(wire)));
            let optional = !required.contains(&wire.as_str());

            body.push_str(&rename(&ident, wire));
            if optional && ty.starts_with("Option<") {
                // Absent and null say different things here: `None` is absent, `Some(None)` is null.
                ty = format!("Option<{ty}>");
                body.push_str("    #[serde(default, skip_serializing_if = \"Option::is_none\", deserialize_with = \"present\")]\n");
            } else if optional {
                ty = format!("Option<{ty}>");
                body.push_str("    #[serde(default, skip_serializing_if = \"Option::is_none\")]\n");
            }
            let _ = writeln!(body, "    pub {ident}: {ty},");
        }

        if matches!(
            node.get("additionalProperties"),
            Some(Value::Object(_)) | Some(Value::Bool(true))
        ) {
            body.push_str("    #[serde(flatten)]\n    pub rest: serde_json::Map<String, serde_json::Value>,\n");
        }

        // Unknown keys are dropped, never refused: a newer agent may add one, and the app must still read the rest.
        let _ = write!(self.out, "{DERIVE}pub struct {name} {{\n{body}}}\n\n");

        name
    }

    fn union(&mut self, options: &[Value], hint: &str) -> String {
        let concrete: Vec<&Value> = options.iter().filter(|option| !is_null(option)).collect();

        if concrete.len() < options.len() && concrete.len() == 1 {
            let inner = self.ty(concrete[0], hint);
            return if inner.starts_with("Option<") {
                inner
            } else {
                format!("Option<{inner}>")
            };
        }

        if options.iter().all(|option| {
            option.get("type").and_then(Value::as_str) == Some("string")
                && option.get("enum").is_none()
        }) {
            return "String".to_string();
        }

        if let Some(tag) = shared_tag(options) {
            return self.tagged(options, hint, &tag);
        }

        let (name, done) = self.begin(shape_key(&Value::Array(options.to_vec()), None), hint);
        if done {
            return name;
        }

        assert!(
            told_apart(options),
            "{hint}: an untagged union whose objects no required key tells apart would read one as another"
        );

        let mut body = format!("{DERIVE}#[serde(untagged)]\npub enum {name} {{\n");

        for (index, option) in options.iter().enumerate() {
            let ty = self.ty(option, &format!("{hint}{index}"));
            let _ = writeln!(body, "    V{index}({ty}),");
        }
        body.push_str("}\n\n");
        self.out.push_str(&body);

        name
    }

    fn tagged(&mut self, options: &[Value], hint: &str, tag: &str) -> String {
        let (name, done) = self.begin(shape_key(&Value::Array(options.to_vec()), Some(tag)), hint);
        if done {
            return name;
        }

        let mut body = format!("{DERIVE}#[serde(tag = {tag:?})]\npub enum {name} {{\n");

        for option in options {
            let values = tag_values(option, tag);
            let empty = Map::new();
            let properties = option
                .get("properties")
                .and_then(Value::as_object)
                .unwrap_or(&empty);
            let first = values.first().map(String::as_str).unwrap_or_default();
            let ty = self.fields(
                properties,
                option,
                &format!("{hint}{}", pascal(first)),
                Some(tag),
            );

            // A branch several tag values share is one variant per value, so the value written back is the one read.
            for value in &values {
                let variant = pascal(value);
                let _ = write!(
                    body,
                    "    #[serde(rename = {value:?})]\n    {variant}({ty}),\n"
                );
            }
        }
        body.push_str("}\n\n");
        self.out.push_str(&body);

        name
    }
}

/// Unknown keys are dropped, so an object branch must be refused by the others through a key it requires:
/// one they do not have, or one they fix to another constant.
fn told_apart(options: &[Value]) -> bool {
    let objects: Vec<&Value> = options
        .iter()
        .filter(|option| option.get("properties").is_some())
        .collect();

    objects.iter().enumerate().all(|(index, option)| {
        let required = option
            .get("required")
            .and_then(Value::as_array)
            .map(|keys| keys.iter().filter_map(Value::as_str).collect::<Vec<_>>())
            .unwrap_or_default();

        objects
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .all(|(_, other)| {
                required.iter().any(|key| {
                    let mine = option.pointer(&format!("/properties/{key}/const"));
                    match other.pointer(&format!("/properties/{key}")) {
                        None => true,
                        Some(theirs) => {
                            mine.is_some()
                                && theirs.get("const").is_some()
                                && theirs.get("const") != mine
                        }
                    }
                })
            })
    })
}

/// The values a branch's tag property allows: its `const`, or every string of its `enum`.
fn tag_values(option: &Value, key: &str) -> Vec<String> {
    let Some(schema) = option.pointer(&format!("/properties/{key}")) else {
        return Vec::new();
    };

    if let Some(value) = schema.get("const").and_then(Value::as_str) {
        return vec![value.to_owned()];
    }

    schema
        .get("enum")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// A property every branch requires and fixes to values no other branch allows.
fn shared_tag(options: &[Value]) -> Option<String> {
    let first = options.first()?.get("properties")?.as_object()?;

    first
        .keys()
        .find(|key| {
            let mut seen = BTreeSet::new();

            options.iter().all(|option| {
                let required = option
                    .get("required")
                    .and_then(Value::as_array)
                    .is_some_and(|list| list.iter().any(|item| item.as_str() == Some(key)));
                let values = tag_values(option, key);

                required && !values.is_empty() && values.into_iter().all(|value| seen.insert(value))
            })
        })
        .cloned()
}

fn command_lists(definitions: &Map<String, Value>) -> String {
    let mut out = String::new();

    for (definition, constant) in [
        ("RestrictedCommands", "RESTRICTED_COMMANDS"),
        ("UnenrolledCommands", "UNENROLLED_COMMANDS"),
        ("MigrationCommands", "MIGRATION_COMMANDS"),
        ("LimitedCommands", "LIMITED_COMMANDS"),
    ] {
        let names: Vec<String> = definitions[definition]["enum"]
            .as_array()
            .expect("command lists are enums")
            .iter()
            .filter_map(Value::as_str)
            .map(|name| format!("{name:?}"))
            .collect();
        let _ = writeln!(
            out,
            "pub const {constant}: &[&str] = &[{}];",
            names.join(", ")
        );
    }

    out
}

fn generations(schema: &Value) -> String {
    let mut out = String::from("pub const GENERATIONS: &[(u32, &str, &str)] = &[\n");

    for row in schema["compatibility"]
        .as_array()
        .expect("schema.json has compatibility")
    {
        let _ = writeln!(
            out,
            "    ({}, {:?}, {:?}),",
            row["protocol"],
            row["app"].as_str().unwrap_or_default(),
            row["agent"].as_str().unwrap_or_default()
        );
    }
    out.push_str("];\n");

    out
}

// The per-command timeouts only exist in TypeScript; read them there until they are exported as data.
fn timeouts(manifest: &std::path::Path) -> String {
    let path = manifest.join(TIMEOUTS);
    println!("cargo::rerun-if-changed={}", path.display());

    let text = std::fs::read_to_string(&path).expect("timeouts.ts is readable");
    let mut constants = std::collections::BTreeMap::new();
    let mut entries = Vec::new();

    for line in text.lines() {
        let line = line.trim().trim_end_matches(',');

        let declaration = line
            .strip_prefix("export const ")
            .or_else(|| line.strip_prefix("const "));

        if let Some(rest) = declaration {
            let number = rest.split_once(" = ").and_then(|(name, value)| {
                Some((name, value.replace('_', "").parse::<u64>().ok()?))
            });
            if let Some((name, number)) = number {
                constants.insert(name.to_string(), number);
            }
            continue;
        }

        let entry = line.split_once(": ").filter(|(command, constant)| {
            !command.starts_with("//")
                && constant.chars().all(|c| c.is_ascii_uppercase() || c == '_')
        });
        if let Some((command, constant)) = entry {
            entries.push((command.trim_matches('"').to_string(), constant.to_string()));
        }
    }

    let default = constants["DEFAULT_TIMEOUT_MS"];
    let mut out = format!(
        "pub const DEFAULT_TIMEOUT_MS: u64 = {default};\npub const COMMAND_TIMEOUTS_MS: &[(&str, u64)] = &[\n"
    );
    for (command, constant) in entries {
        let _ = writeln!(out, "    ({command:?}, {}),", constants[&constant]);
    }
    out.push_str("];\n");

    out
}

/// `BACKUP_KDF` and `BACKUP_CONTAINER` only exist in TypeScript too: each `key: value` line becomes a constant.
fn backup_constants(manifest: &std::path::Path) -> String {
    let path = manifest.join(BACKUP);
    println!("cargo::rerun-if-changed={}", path.display());

    let text = std::fs::read_to_string(&path).expect("backup/index.ts is readable");
    let mut out = String::new();

    for (object, prefix) in [("BACKUP_KDF", "BACKUP_KDF"), ("BACKUP_CONTAINER", "BACKUP")] {
        let start = text
            .find(&format!("export const {object} = {{"))
            .expect("backup/index.ts declares its constants");
        let body = &text[start..];
        let body = &body[..body.find('}').expect("the object closes")];

        for line in body.lines().skip(1) {
            let Some((key, value)) = line.trim().trim_end_matches(',').split_once(": ") else {
                continue;
            };
            let name = format!("{prefix}_{}", screaming(key));

            if let Ok(number) = value.replace('_', "").parse::<u64>() {
                let _ = writeln!(out, "pub const {name}: u64 = {number};");
            } else if let Ok(text) = serde_json::from_str::<String>(value) {
                let _ = writeln!(out, "pub const {name}: &str = {text:?};");
            }
        }
    }

    // The name a person gives a backup: its bound and the expression it must match.
    for name in ["BACKUP_NAME_MAX", "BACKUP_NAME_PATTERN"] {
        let start = text
            .find(&format!("export const {name} ="))
            .expect("backup/index.ts names the backup name rules");
        let value = text[start..]
            .split_once('=')
            .map(|(_, rest)| rest.trim_start())
            .and_then(|rest| rest.lines().next())
            .unwrap_or_default()
            .trim();

        if let Ok(number) = value.replace('_', "").parse::<u64>() {
            let _ = writeln!(out, "pub const {name}: usize = {number};");
        } else {
            let pattern: String =
                serde_json::from_str(value).expect("the name pattern is a string");
            let _ = writeln!(out, "pub const {name}: &str = {pattern:?};");
        }
    }

    out
}

fn screaming(camel: &str) -> String {
    let mut out = String::new();

    for character in camel.chars() {
        if character.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(character.to_ascii_uppercase());
    }

    out
}

// The free servers per organization only exist in TypeScript too.
fn free_servers(manifest: &std::path::Path) -> String {
    let path = manifest.join(PLANS);
    println!("cargo::rerun-if-changed={}", path.display());

    let text = std::fs::read_to_string(&path).expect("plans/index.ts is readable");
    let count = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("export const FREE_SERVERS = "))
        .and_then(|value| value.trim().parse::<u32>().ok())
        .expect("plans/index.ts names FREE_SERVERS");

    format!("pub const FREE_SERVERS: u32 = {count};\n")
}

fn main() {
    let manifest =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let path = manifest.join(SCHEMA);
    println!("cargo::rerun-if-changed={}", path.display());

    let text = std::fs::read_to_string(&path).expect("schema.json is readable");
    let schema: Value = serde_json::from_str(&text).expect("schema.json is JSON");
    let definitions = schema["$defs"].as_object().expect("schema.json has $defs");

    let mut generator = Generator {
        names: BTreeSet::new(),
        out: String::new(),
        hints: BTreeMap::new(),
        chosen: BTreeMap::new(),
        emitted: BTreeSet::new(),
    };

    for (name, node) in definitions {
        generator.ty(node, name);
    }
    generator.choose(&definitions.keys().cloned().collect());

    let mut roundtrip = String::from(
        "fn roundtrip(name: &str, value: serde_json::Value) -> Option<Result<serde_json::Value, serde_json::Error>> {\n    match name {\n",
    );

    for (name, node) in definitions {
        let ty = generator.ty(node, name);
        if ty != *name {
            let _ = write!(generator.out, "pub type {name} = {ty};\n\n");
        }
        let _ = writeln!(
            roundtrip,
            "        {name:?} => Some(serde_json::from_value::<pupitre_contract::schema::{name}>(value).and_then(serde_json::to_value)),"
        );
    }
    roundtrip.push_str("        _ => None,\n    }\n}\n");

    let mut params = String::from(
        "pub fn params_of(definition: &str, value: serde_json::Value) -> Option<Result<serde_json::Value, serde_json::Error>> {\n    match definition {\n",
    );
    for name in definitions.keys().filter(|name| name.ends_with("Params")) {
        let _ = writeln!(
            params,
            "        {name:?} => Some(serde_json::from_value::<{name}>(value).and_then(serde_json::to_value)),"
        );
    }
    params.push_str("        _ => None,\n    }\n}\n");
    generator.out.push_str(&params);

    let mut results = String::from(
        "pub fn result_of(definition: &str, value: serde_json::Value) -> Option<Result<serde_json::Value, serde_json::Error>> {\n    match definition {\n",
    );
    for name in definitions.keys().filter(|name| name.ends_with("Result")) {
        let _ = writeln!(
            results,
            "        {name:?} => Some(serde_json::from_value::<{name}>(value).and_then(serde_json::to_value)),"
        );
    }
    results.push_str("        _ => None,\n    }\n}\n");
    generator.out.push_str(&results);

    let mut formats = String::from("pub const FIELD_FORMATS: &[(&str, &str)] = &[\n");
    for (name, pattern) in schema
        .pointer("/$defs/FieldFormats/const")
        .and_then(Value::as_object)
        .expect("schema.json has FieldFormats")
    {
        let _ = writeln!(
            formats,
            "    ({name:?}, {:?}),",
            pattern.as_str().unwrap_or_default()
        );
    }
    formats.push_str("];\n");
    generator.out.push_str(&formats);
    generator.out.push_str(&command_lists(definitions));
    generator.out.push_str(&generations(&schema));
    generator.out.push_str(&timeouts(&manifest));
    generator.out.push_str(&free_servers(&manifest));
    generator.out.push_str(&backup_constants(&manifest));

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    std::fs::write(out.join("schema.rs"), generator.out).expect("OUT_DIR is writable");
    std::fs::write(out.join("roundtrip.rs"), roundtrip).expect("OUT_DIR is writable");
}
