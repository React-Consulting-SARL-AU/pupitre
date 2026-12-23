use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

use crate::{Preset, const_of};

pub static PRESETS: LazyLock<Vec<Preset>> = LazyLock::new(|| const_of("Presets"));

pub static MANDATORY_MODULES: LazyLock<Vec<String>> = LazyLock::new(|| const_of("MandatoryModules"));

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct InfisicalConstants {
    pub default_domain: String,
    pub client_id_pattern: String,
    pub client_id_max: i64,
}

pub static INFISICAL: LazyLock<InfisicalConstants> = LazyLock::new(|| const_of("Infisical"));

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ProjectRulesConstants {
    pub port_span_max: i64,
    pub port_span_default: i64,
    pub port_span_capability: String,
    pub repo_capability: String,
    pub dir_capability: String,
    pub bare_capability: String,
    pub naming_capability: String,
    pub affix_pattern: String,
    pub affix_max: usize,
    pub dir_pattern: String,
    pub dir_max: usize,
}

pub static PROJECT_RULES: LazyLock<ProjectRulesConstants> = LazyLock::new(|| const_of("ProjectRules"));

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct DbQueryConstants {
    pub timeout_ms: i64,
    pub output_max_bytes: i64,
    pub query_max_length: i64,
}

pub static DB_QUERY: LazyLock<DbQueryConstants> = LazyLock::new(|| const_of("DbQuery"));

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct FollowConstants {
    pub limit_ms: i64,
}

pub static FOLLOW: LazyLock<FollowConstants> = LazyLock::new(|| const_of("Follow"));

pub static FIELD_FORMATS: LazyLock<BTreeMap<String, String>> = LazyLock::new(|| const_of("FieldFormats"));

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{enumeration, validate_value};

    #[test]
    fn a_followed_journal_lasts_the_quarter_hour_the_schema_gives() {
        assert_eq!(FOLLOW.limit_ms, 900_000);
    }

    #[test]
    fn presets_come_from_the_schema() {
        assert!(!PRESETS.is_empty());
        validate_value("Presets", &*PRESETS).unwrap();

        for preset in PRESETS.iter() {
            validate_value("Preset", preset).unwrap();
        }

        let declared: Vec<String> =
            serde_json::from_value(crate::definition("Preset").unwrap()["properties"]["id"]["enum"].clone()).unwrap();
        for id in declared {
            assert!(PRESETS.iter().any(|preset| preset.id == id), "preset {id} is in the schema but not in PRESETS");
        }

        assert!(!MANDATORY_MODULES.is_empty());
        assert!(MANDATORY_MODULES.iter().all(|id| id.starts_with("core.")));
        assert_eq!(PRESETS[2].modules.as_deref(), Some(MANDATORY_MODULES.as_slice()));
    }

    #[test]
    fn categories_and_architectures_match_the_schema() {
        let manifest = crate::definition("Manifest").unwrap();
        let categories: Vec<String> = serde_json::from_value(manifest["properties"]["category"]["enum"].clone()).unwrap();
        let architectures: Vec<String> = serde_json::from_value(manifest["properties"]["arch"]["items"]["enum"].clone()).unwrap();

        assert_eq!(categories, crate::CATEGORIES);
        assert_eq!(architectures, crate::ARCHITECTURES);
        assert!(!enumeration("LimitedCommands").is_empty());
    }
}
