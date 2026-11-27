use std::collections::BTreeMap;
use std::sync::LazyLock;

use gocompat::json::Value;
use serde::Deserialize;
use serde::de::DeserializeOwned;

mod backup;
mod compat;
mod constants;
mod errors;
mod fields;
mod keys;
mod privilege;
mod report;
mod types;
mod validate;

pub use backup::*;
pub use compat::*;
pub use constants::*;
pub use errors::*;
pub use fields::*;
pub use keys::*;
pub use privilege::*;
pub use types::*;
pub use validate::*;

/// Exported by `bun run contracts:export` next to the Go agent: one schema for both binaries while they coexist.
pub const SCHEMA: &[u8] = include_bytes!("../../../../agent/internal/contract/schema.json");

#[derive(Deserialize)]
struct SchemaDocument {
    protocol: i64,
    compatibility: Vec<Generation>,
    #[serde(rename = "$defs")]
    defs: BTreeMap<String, Value>,
}

static SPEC: LazyLock<SchemaDocument> = LazyLock::new(|| match gocompat::json::unmarshal(SCHEMA) {
    Ok(document) => document,
    Err(error) => panic!("contract: schema.json is not valid JSON: {error}"),
});

pub fn protocol_version() -> i64 {
    SPEC.protocol
}

pub fn definition(name: &str) -> Option<&'static Value> {
    SPEC.defs.get(name)
}

pub fn definition_names() -> Vec<String> {
    SPEC.defs.keys().cloned().collect()
}

pub fn params_definition(cmd: &str) -> String {
    definition_name(cmd) + "Params"
}

pub fn result_definition(cmd: &str) -> String {
    definition_name(cmd) + "Result"
}

fn definition_name(cmd: &str) -> String {
    cmd.split(['.', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            let first = chars.next().map(|c| c.to_ascii_uppercase()).unwrap_or_default();

            format!("{first}{}", chars.as_str())
        })
        .collect()
}

fn unmarshal_definition<T: DeserializeOwned>(name: &str) -> T {
    let Some(raw) = definition(name) else {
        panic!("contract: schema.json has no {name} definition");
    };

    match serde_json::from_value(raw.clone()) {
        Ok(value) => value,
        Err(error) => panic!("contract: {name} definition is unreadable: {error}"),
    }
}

pub fn const_of<T: DeserializeOwned>(name: &str) -> T {
    #[derive(Deserialize)]
    struct Exported<T> {
        #[serde(rename = "const")]
        value: T,
    }

    unmarshal_definition::<Exported<T>>(name).value
}

pub fn enumeration(name: &str) -> Vec<String> {
    #[derive(Deserialize)]
    struct Exported {
        #[serde(rename = "enum", default)]
        values: Vec<String>,
    }

    let exported: Exported = unmarshal_definition(name);
    if exported.values.is_empty() {
        panic!("contract: {name} definition has no enum");
    }

    exported.values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_definition_follows_the_export_naming() {
        assert_eq!(params_definition("project.git_status"), "ProjectGitStatusParams");
        assert_eq!(result_definition("hello"), "HelloResult");
        assert_eq!(params_definition("backup.restore.setup"), "BackupRestoreSetupParams");
    }

    #[test]
    fn the_protocol_version_comes_from_the_schema() {
        assert_eq!(protocol_version(), 3);
        assert!(definition("Request").is_some());
    }
}
