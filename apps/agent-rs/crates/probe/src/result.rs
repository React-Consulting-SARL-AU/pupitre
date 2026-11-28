use gocompat::json::{RawValue, is_zero};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Verdict;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Port {
    pub port: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub process: String,
}

/// A JSON number with one decimal: probe.sh and the Rust probe format gigabytes identically, byte for byte.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decimal(pub String);

impl Serialize for Decimal {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let text = if self.0.is_empty() { "0.0" } else { &self.0 };

        RawValue::from_string(text.to_string()).map_err(serde::ser::Error::custom)?.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Decimal {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Decimal, D::Error> {
        let raw = Box::<RawValue>::deserialize(deserializer)?;

        Ok(Decimal(raw.get().trim_matches('"').to_string()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProbeResult {
    pub os: String,
    pub version: String,
    pub arch: String,
    pub ram_mb: i64,
    pub disk_free_gb: Decimal,
    pub sudo: bool,
    pub ports: Vec<Port>,
    pub docker: bool,
    pub panel: Option<String>,
    pub agent_version: Option<String>,
    pub installed_modules: Vec<String>,
    pub verdict: Verdict,
}

impl ProbeResult {
    /// What `pupitred probe` prints: an Encoder without HTML escaping, newline included.
    pub fn json(&self) -> Vec<u8> {
        gocompat::json::line(self)
    }
}
