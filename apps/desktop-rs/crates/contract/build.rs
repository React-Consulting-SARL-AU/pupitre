use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use serde_json::{Map, Value};

/// The agent's exported contract (schema and fixtures), the one place to change when it moves.
const AGENT_CONTRACT: &str = "../../../agent-rs/contract";

/// The app's own contract tables, exported by `packages/shared` next to this workspace.
const APP_CONTRACT: &str = "../../contract";

/// The transcripts the Electron app's tests recorded against the agent, replayed by this workspace's tests.
const TRANSCRIPTS: &str = "../../testdata/transcripts";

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

/// One Rust constant per contract value: a string, a whole number, a list of strings, or a map of names to numbers.
fn constant(out: &mut String, name: &str, kind: &str, value: &Value) {
    let missing = || -> ! { panic!("the contract has no value of the right kind for {name}") };

    match kind {
        "str" => {
            let _ = writeln!(
                out,
                "pub const {name}: &str = {:?};",
                value.as_str().unwrap_or_else(|| missing())
            );
        }
        "u32" | "u64" | "usize" => {
            let _ = writeln!(
                out,
                "pub const {name}: {kind} = {};",
                value.as_u64().unwrap_or_else(|| missing())
            );
        }
        "list" => {
            let items: Vec<String> = value
                .as_array()
                .unwrap_or_else(|| missing())
                .iter()
                .map(|item| format!("{:?}", item.as_str().unwrap_or_else(|| missing())))
                .collect();
            let _ = writeln!(out, "pub const {name}: &[&str] = &[{}];", items.join(", "));
        }
        "numbers" => {
            let pairs: Vec<String> = value
                .as_object()
                .unwrap_or_else(|| missing())
                .iter()
                .map(|(key, number)| {
                    format!(
                        "({key:?}, {})",
                        number.as_u64().unwrap_or_else(|| missing())
                    )
                })
                .collect();
            let _ = writeln!(
                out,
                "pub const {name}: &[(&str, u64)] = &[{}];",
                pairs.join(", ")
            );
        }
        _ => panic!("unknown constant kind {kind}"),
    }
}

/// The tables of the app contract (`app.json`) and the constants `schema.json` carries beside its definitions.
const TABLES: &[(&str, &str, &str, &str)] = &[
    (
        "app",
        "DEFAULT_TIMEOUT_MS",
        "u64",
        "/$defs/CommandTimeouts/const/default_ms",
    ),
    (
        "app",
        "FOLLOW_TIMEOUT_MS",
        "u64",
        "/$defs/CommandTimeouts/const/follow_ms",
    ),
    (
        "app",
        "COMMAND_TIMEOUTS_MS",
        "numbers",
        "/$defs/CommandTimeouts/const/commands",
    ),
    (
        "app",
        "FOLLOW_COMMANDS",
        "list",
        "/$defs/Channels/const/follow",
    ),
    (
        "app",
        "FILES_COMMANDS",
        "list",
        "/$defs/Channels/const/files",
    ),
    (
        "app",
        "REMOVAL_COMMANDS",
        "list",
        "/$defs/Channels/const/removal",
    ),
    ("app", "WORK_COMMANDS", "list", "/$defs/Channels/const/work"),
    (
        "app",
        "WORK_ABOVE_MS",
        "u64",
        "/$defs/Channels/const/work_above_ms",
    ),
    (
        "app",
        "RESUMABLE_COMMANDS",
        "list",
        "/$defs/Channels/const/resumable",
    ),
    (
        "app",
        "CREDENTIAL_COMMANDS",
        "list",
        "/$defs/Channels/const/credential",
    ),
    (
        "app",
        "CONNECTION_KINDS",
        "list",
        "/$defs/ConnectionKinds/const",
    ),
    (
        "app",
        "ORIGIN_APP",
        "str",
        "/$defs/Platform/const/origins/app",
    ),
    (
        "app",
        "ORIGIN_SITE",
        "str",
        "/$defs/Platform/const/origins/site",
    ),
    (
        "app",
        "KEY_APPROVAL_NAMESPACE",
        "str",
        "/$defs/KeyApprovals/const/namespace",
    ),
    (
        "app",
        "KEY_APPROVAL_HEADER",
        "str",
        "/$defs/KeyApprovals/const/header",
    ),
    (
        "app",
        "ORIGIN_DOWNLOADS",
        "str",
        "/$defs/Platform/const/origins/downloads",
    ),
    (
        "app",
        "ORIGIN_DEV_TUNNEL",
        "str",
        "/$defs/Platform/const/origins/dev_tunnel",
    ),
    (
        "app",
        "ORIGIN_DEV_CONSOLE",
        "str",
        "/$defs/Platform/const/origins/dev_console",
    ),
    (
        "app",
        "PLATFORM_API_PATH",
        "str",
        "/$defs/Platform/const/api_path",
    ),
    (
        "app",
        "SUPPORT_CONTACT",
        "str",
        "/$defs/Platform/const/support_contact",
    ),
    (
        "app",
        "DESKTOP_CLIENT_ID",
        "str",
        "/$defs/Platform/const/desktop_client_id",
    ),
    (
        "app",
        "FREE_SERVERS",
        "u32",
        "/$defs/Platform/const/free_servers",
    ),
    (
        "app",
        "RELEASE_PUBLIC_KEY",
        "str",
        "/$defs/Releases/const/public_key",
    ),
    (
        "app",
        "SEMVER_PATTERN",
        "str",
        "/$defs/Releases/const/semver_pattern",
    ),
    (
        "app",
        "RELEASE_CHANNELS",
        "list",
        "/$defs/Releases/const/channels",
    ),
    (
        "app",
        "RELEASE_SYSTEMS",
        "list",
        "/$defs/Releases/const/systems",
    ),
    (
        "app",
        "RELEASE_ARCHITECTURES",
        "list",
        "/$defs/Releases/const/architectures",
    ),
    (
        "app",
        "UPDATE_FORMATS",
        "list",
        "/$defs/Releases/const/update_formats",
    ),
    (
        "app",
        "UPDATE_MANIFEST",
        "str",
        "/$defs/Releases/const/update_manifest",
    ),
    (
        "schema",
        "PORT_SPAN_MAX",
        "u64",
        "/$defs/ProjectRules/const/port_span_max",
    ),
    (
        "schema",
        "PORT_SPAN_DEFAULT",
        "u64",
        "/$defs/ProjectRules/const/port_span_default",
    ),
    (
        "schema",
        "PORT_SPAN_CAPABILITY",
        "str",
        "/$defs/ProjectRules/const/port_span_capability",
    ),
    (
        "schema",
        "PROJECT_REPO_CAPABILITY",
        "str",
        "/$defs/ProjectRules/const/repo_capability",
    ),
    (
        "schema",
        "PROJECT_DIR_CAPABILITY",
        "str",
        "/$defs/ProjectRules/const/dir_capability",
    ),
    (
        "schema",
        "PROJECT_DIR_PATTERN",
        "str",
        "/$defs/ProjectRules/const/dir_pattern",
    ),
    (
        "schema",
        "PROJECT_DIR_MAX",
        "u64",
        "/$defs/ProjectRules/const/dir_max",
    ),
    (
        "schema",
        "PROJECT_BARE_CAPABILITY",
        "str",
        "/$defs/ProjectRules/const/bare_capability",
    ),
    (
        "schema",
        "PROJECT_NAMING_CAPABILITY",
        "str",
        "/$defs/ProjectRules/const/naming_capability",
    ),
    (
        "schema",
        "NAME_AFFIX_PATTERN",
        "str",
        "/$defs/ProjectRules/const/affix_pattern",
    ),
    (
        "schema",
        "NAME_AFFIX_MAX",
        "u64",
        "/$defs/ProjectRules/const/affix_max",
    ),
    (
        "schema",
        "FOLLOW_LIMIT_MS",
        "u64",
        "/$defs/Follow/const/limit_ms",
    ),
    (
        "schema",
        "BACKUP_KDF_ALG",
        "str",
        "/$defs/Backup/const/kdf/alg",
    ),
    (
        "schema",
        "BACKUP_KDF_ITERATIONS",
        "u64",
        "/$defs/Backup/const/kdf/iterations",
    ),
    (
        "schema",
        "BACKUP_KDF_SALT_BYTES",
        "u64",
        "/$defs/Backup/const/kdf/saltBytes",
    ),
    (
        "schema",
        "BACKUP_KDF_KEY_BYTES",
        "u64",
        "/$defs/Backup/const/kdf/keyBytes",
    ),
    (
        "schema",
        "BACKUP_MAGIC",
        "str",
        "/$defs/Backup/const/container/magic",
    ),
    (
        "schema",
        "BACKUP_HEADER_BYTES",
        "u64",
        "/$defs/Backup/const/container/headerBytes",
    ),
    (
        "schema",
        "BACKUP_CHUNK_BYTES",
        "u64",
        "/$defs/Backup/const/container/chunkBytes",
    ),
    (
        "schema",
        "BACKUP_MIN_CHUNK_BYTES",
        "u64",
        "/$defs/Backup/const/container/minChunkBytes",
    ),
    (
        "schema",
        "BACKUP_MAX_CHUNK_BYTES",
        "u64",
        "/$defs/Backup/const/container/maxChunkBytes",
    ),
    (
        "schema",
        "BACKUP_TAG_BYTES",
        "u64",
        "/$defs/Backup/const/container/tagBytes",
    ),
    (
        "schema",
        "BACKUP_INFO",
        "str",
        "/$defs/Backup/const/container/info",
    ),
    (
        "schema",
        "BACKUP_NAME_MAX",
        "usize",
        "/$defs/Backup/const/name_max",
    ),
    (
        "schema",
        "BACKUP_NAME_PATTERN",
        "str",
        "/$defs/Backup/const/name_pattern",
    ),
    (
        "schema",
        "KEY_APPROVAL_KEY_PATTERN",
        "str",
        "/$defs/KeyApprovalRules/const/key_pattern",
    ),
    (
        "schema",
        "KEY_APPROVAL_FINGERPRINT_PATTERN",
        "str",
        "/$defs/KeyApprovalRules/const/fingerprint_pattern",
    ),
    (
        "schema",
        "KEY_APPROVAL_SERVER_ID_PATTERN",
        "str",
        "/$defs/KeyApprovalRules/const/server_id_pattern",
    ),
    (
        "schema",
        "KEY_APPROVAL_USER_ID_PATTERN",
        "str",
        "/$defs/KeyApproval/properties/user_id/pattern",
    ),
    (
        "schema",
        "KEY_APPROVAL_ISSUED_AT_PATTERN",
        "str",
        "/$defs/KeyApproval/properties/issued_at/pattern",
    ),
    (
        "schema",
        "KEY_APPROVAL_SIGNATURE_PATTERN",
        "str",
        "/$defs/KeyApproval/properties/signature/pattern",
    ),
    (
        "schema",
        "KEY_APPROVAL_KEY_MAX",
        "usize",
        "/$defs/KeyApproval/properties/public_key/maxLength",
    ),
    (
        "schema",
        "KEY_APPROVAL_SIGNATURE_MAX",
        "usize",
        "/$defs/KeyApproval/properties/signature/maxLength",
    ),
];

fn tables(app: &Value, schema: &Value) -> String {
    let mut out = String::new();

    for (source, name, kind, pointer) in TABLES {
        let root = if *source == "app" { app } else { schema };
        let value = root
            .pointer(pointer)
            .unwrap_or_else(|| panic!("{source} has no {pointer}"));

        constant(&mut out, name, kind, value);
    }

    out.push_str(&escalations(app));
    out
}

/// A limited command turns privileged when what it sends unprotects (`unprotects`: where to look) or sets a flag.
fn escalations(app: &Value) -> String {
    let table = app
        .pointer("/$defs/PrivilegeEscalations/const")
        .and_then(Value::as_object)
        .expect("app.json has PrivilegeEscalations");
    let mut unprotects = Vec::new();
    let mut flags = Vec::new();

    for (command, rule) in table {
        let path = |key: &str| {
            rule.get(key).and_then(Value::as_array).map(|parts| {
                parts
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|part| format!("{part:?}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
        };

        if let Some(path) = path("unprotects") {
            unprotects.push(format!("({command:?}, &[{path}])"));
        }
        if let Some(path) = path("flag") {
            flags.push(format!("({command:?}, &[{path}])"));
        }
    }

    format!(
        "pub const PRIVILEGE_UNPROTECTS: &[(&str, &[&str])] = &[{}];\npub const PRIVILEGE_FLAGS: &[(&str, &[&str])] = &[{}];\n",
        unprotects.join(", "),
        flags.join(", ")
    )
}

fn main() {
    let manifest =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let agent_contract = manifest.join(AGENT_CONTRACT);
    let app_contract = manifest.join(APP_CONTRACT);

    let read = |path: PathBuf| -> Value {
        println!("cargo::rerun-if-changed={}", path.display());
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{} unreadable: {error}", path.display()));
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    };
    let schema = read(agent_contract.join("schema.json"));
    let app = read(app_contract.join("app.json"));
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
    generator.out.push_str(&tables(&app, &schema));

    // Tests in every crate read the fixtures beside each contract through these, never through a path of their own.
    let _ = writeln!(
        generator.out,
        "pub const AGENT_CONTRACT_DIR: &str = {:?};\npub const APP_CONTRACT_DIR: &str = {:?};\npub const TRANSCRIPTS_DIR: &str = {:?};",
        agent_contract.display().to_string(),
        app_contract.display().to_string(),
        manifest.join(TRANSCRIPTS).display().to_string()
    );

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    std::fs::write(out.join("schema.rs"), generator.out).expect("OUT_DIR is writable");
    std::fs::write(out.join("roundtrip.rs"), roundtrip).expect("OUT_DIR is writable");
}
