use std::collections::BTreeMap;
use std::fmt;

use gocompat::json::{Map, Value};

use crate::{Naming, Process, Project, Route, Row};

/// encoding/json's UnmarshalTypeError, worded as Go words it: a migration reports it as is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mismatch(String);

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Mismatch {}

type Decoded<T> = Result<T, Mismatch>;

/// Where the decoder stands: the struct holding the field and the path of JSON names from the root.
#[derive(Clone, Default)]
struct Scope {
    owner: &'static str,
    path: String,
}

impl Scope {
    fn enter(&self, owner: &'static str, name: &str) -> Scope {
        let path = if self.path.is_empty() { name.to_string() } else { format!("{}.{name}", self.path) };

        Scope { owner, path }
    }

    fn refuse<T>(&self, value: &Value, kind: &str) -> Decoded<T> {
        let found = match value {
            Value::Bool(_) => "bool".to_string(),
            Value::Number(_) => "number".to_string(),
            Value::String(_) => "string".to_string(),
            Value::Array(_) => "array".to_string(),
            Value::Object(_) => "object".to_string(),
            Value::Null => "null".to_string(),
        };

        self.refuse_as(&found, kind)
    }

    fn refuse_as<T>(&self, found: &str, kind: &str) -> Decoded<T> {
        if self.owner.is_empty() {
            return Err(Mismatch(format!("json: cannot unmarshal {found} into Go value of type {kind}")));
        }

        Err(Mismatch(format!("json: cannot unmarshal {found} into Go struct field {}.{} of type {kind}", self.owner, self.path)))
    }
}

/// json.Unmarshal into Project: keys matched case-insensitively, null leaving the zero value, every type checked.
pub fn project(value: &Value) -> Decoded<Project> {
    project_in(&Scope::default(), value)
}

/// json.Unmarshal into the legacy one-process Row, as the migration of the old local file reads it.
pub fn row(value: &Value) -> Decoded<Row> {
    let scope = Scope::default();
    let Some(fields) = object(&scope, value, "registry.Row")? else {
        return Ok(Row::default());
    };

    let at = |name: &str| scope.enter("Row", name);

    Ok(Row {
        name: string(&at("name"), field(fields, "name"))?,
        dir: string(&at("dir"), field(fields, "dir"))?,
        repo: string(&at("repo"), field(fields, "repo"))?,
        pkgmgr: string(&at("pkgmgr"), field(fields, "pkgmgr"))?,
        host: string(&at("host"), field(fields, "host"))?,
        port: integer(&at("port"), field(fields, "port"))?,
        routes: list(&at("routes"), field(fields, "routes"), "[]registry.Route", route)?,
        cmd: string(&at("cmd"), field(fields, "cmd"))?,
        install: string(&at("install"), field(fields, "install"))?,
        branch: string(&at("branch"), field(fields, "branch"))?,
    })
}

/// The name a row carries, for the journal: json.Unmarshal into struct{ Name string }.
pub fn name(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some(String::new()),
        Value::Object(fields) => string(&Scope::default(), field(fields, "name")).ok(),
        _ => None,
    }
}

fn project_in(scope: &Scope, value: &Value) -> Decoded<Project> {
    let Some(fields) = object(scope, value, "registry.Project")? else {
        return Ok(Project::default());
    };

    let at = |name: &str| scope.enter("Project", name);

    Ok(Project {
        name: string(&at("name"), field(fields, "name"))?,
        dir: string(&at("dir"), field(fields, "dir"))?,
        repo: string(&at("repo"), field(fields, "repo"))?,
        branch: string(&at("branch"), field(fields, "branch"))?,
        processes: list(&at("processes"), field(fields, "processes"), "[]registry.Process", process)?,
        boot: boolean(&at("boot"), field(fields, "boot"))?,
        runtimes: runtimes(&at("runtimes"), field(fields, "runtimes"))?,
        protected: boolean(&at("protected"), field(fields, "protected"))?,
        naming: naming(&at("naming"), field(fields, "naming"))?,
        local: false,
    })
}

fn naming(scope: &Scope, value: Option<&Value>) -> Decoded<Option<Naming>> {
    let Some(fields) = object(scope, value.unwrap_or(&Value::Null), "registry.Naming")? else {
        return Ok(None);
    };

    let at = |name: &str| scope.enter("Naming", name);
    let held = Naming::new(&string(&at("prefix"), field(fields, "prefix"))?, &string(&at("suffix"), field(fields, "suffix"))?);

    Ok(Some(held).filter(|naming| !naming.is_empty()))
}

fn process(scope: &Scope, value: &Value) -> Decoded<Process> {
    let Some(fields) = object(scope, value, "registry.Process")? else {
        return Ok(Process::default());
    };

    let at = |name: &str| scope.enter("Process", name);

    Ok(Process {
        id: string(&at("id"), field(fields, "id"))?,
        dir: string(&at("dir"), field(fields, "dir"))?,
        pkgmgr: string(&at("pkgmgr"), field(fields, "pkgmgr"))?,
        host: string(&at("host"), field(fields, "host"))?,
        port: integer(&at("port"), field(fields, "port"))?,
        routes: list(&at("routes"), field(fields, "routes"), "[]registry.Route", route)?,
        cmd: string(&at("cmd"), field(fields, "cmd"))?,
        install: string(&at("install"), field(fields, "install"))?,
        protected: match field(fields, "protected") {
            None | Some(Value::Null) => None,
            Some(Value::Bool(flag)) => Some(*flag),
            Some(other) => return at("protected").refuse(other, "bool"),
        },
        port_span: integer(&at("port_span"), field(fields, "port_span"))?,
    })
}

fn route(scope: &Scope, value: &Value) -> Decoded<Route> {
    let Some(fields) = object(scope, value, "registry.Route")? else {
        return Ok(Route::default());
    };

    let at = |name: &str| scope.enter("Route", name);

    Ok(Route {
        label: string(&at("label"), field(fields, "label"))?,
        port: integer(&at("port"), field(fields, "port"))?,
        hostname: string(&at("hostname"), field(fields, "hostname"))?,
    })
}

fn object<'a>(scope: &Scope, value: &'a Value, kind: &str) -> Decoded<Option<&'a Map<String, Value>>> {
    match value {
        Value::Null => Ok(None),
        Value::Object(fields) => Ok(Some(fields)),
        other => scope.refuse(other, kind),
    }
}

/// An exact key wins; otherwise the last key equal under Go's case folding.
fn field<'a>(fields: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    fields.get(name).or_else(|| fields.iter().rev().find(|(key, _)| folds_to(key, name)).map(|(_, value)| value))
}

pub(crate) fn folds_to(key: &str, name: &str) -> bool {
    let folded = key.chars().map(|character| match character {
        '\u{212A}' => 'k',
        '\u{17F}' => 's',
        other => other.to_ascii_lowercase(),
    });

    folded.eq(name.chars())
}

fn string(scope: &Scope, value: Option<&Value>) -> Decoded<String> {
    match value {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(text)) => Ok(text.clone()),
        Some(other) => scope.refuse(other, "string"),
    }
}

fn boolean(scope: &Scope, value: Option<&Value>) -> Decoded<bool> {
    match value {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(other) => scope.refuse(other, "bool"),
    }
}

/// strconv.ParseInt over the literal as written: 3000.0 and 3e3 are refused, as Go refuses them for an int.
fn integer(scope: &Scope, value: Option<&Value>) -> Decoded<i64> {
    match value {
        None | Some(Value::Null) => Ok(0),
        Some(Value::Number(number)) => {
            let literal = number.to_string();

            match literal.parse() {
                Ok(parsed) => Ok(parsed),
                Err(_) => scope.refuse_as(&format!("number {literal}"), "int"),
            }
        }
        Some(other) => scope.refuse(other, "int"),
    }
}

fn list<T>(scope: &Scope, value: Option<&Value>, kind: &str, element: fn(&Scope, &Value) -> Decoded<T>) -> Decoded<Vec<T>> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items.iter().map(|item| element(scope, item)).collect(),
        Some(other) => scope.refuse(other, kind),
    }
}

fn runtimes(scope: &Scope, value: Option<&Value>) -> Decoded<Option<BTreeMap<String, String>>> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(tools)) => tools
            .iter()
            .map(|(tool, version)| string(scope, Some(version)).map(|version| (tool.clone(), version)))
            .collect::<Decoded<_>>()
            .map(Some),
        Some(other) => scope.refuse(other, "map[string]string"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(raw: &str) -> Decoded<Project> {
        project(&serde_json::from_str(raw).unwrap())
    }

    #[test]
    fn a_row_decodes_as_encoding_json_decodes_it() {
        let read =
            decoded(r#"{"NAME": "web", "dir": null, "processes": [null, {"Port": 3000, "protected": true}], "runtimes": {"node": null}}"#)
                .unwrap();

        assert_eq!(read.name, "web");
        assert_eq!(read.processes, [Process::default(), Process { port: 3000, protected: Some(true), ..Process::default() }]);
        assert_eq!(read.runtimes, Some(BTreeMap::from([("node".to_string(), String::new())])));
        assert_eq!(decoded("null").unwrap(), Project::default());
    }

    #[test]
    fn a_mistyped_field_is_refused_in_go_words() {
        for (raw, want) in [
            (r#""web""#, "json: cannot unmarshal string into Go value of type registry.Project"),
            (
                r#"{"processes": "not a list"}"#,
                "json: cannot unmarshal string into Go struct field Project.processes of type []registry.Process",
            ),
            (
                r#"{"processes": [{"port": 3000.5}]}"#,
                "json: cannot unmarshal number 3000.5 into Go struct field Process.processes.port of type int",
            ),
            (
                r#"{"processes": [{"routes": ["web"]}]}"#,
                "json: cannot unmarshal string into Go struct field Process.processes.routes of type registry.Route",
            ),
            (
                r#"{"processes": [{"routes": [{"label": 1}]}]}"#,
                "json: cannot unmarshal number into Go struct field Route.processes.routes.label of type string",
            ),
            (r#"{"runtimes": []}"#, "json: cannot unmarshal array into Go struct field Project.runtimes of type map[string]string"),
        ] {
            assert_eq!(decoded(raw).unwrap_err().to_string(), want, "{raw}");
        }

        assert_eq!(
            row(&serde_json::from_str(r#"{"port": "3000"}"#).unwrap()).unwrap_err().to_string(),
            "json: cannot unmarshal string into Go struct field Row.port of type int"
        );
    }
}
