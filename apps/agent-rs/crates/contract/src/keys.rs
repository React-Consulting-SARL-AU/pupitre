use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::const_of;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct KeyApprovalRulesConstants {
    pub hashes: Vec<String>,
    pub max_age_seconds: i64,
    pub future_skew_seconds: i64,
    pub key_types: Vec<String>,
    pub key_pattern: String,
    pub fingerprint_pattern: String,
    pub server_id_pattern: String,
}

pub static KEY_APPROVAL_RULES: LazyLock<KeyApprovalRulesConstants> = LazyLock::new(|| const_of("KeyApprovalRules"));

/// An SSHSIG by a device the server already trusts, admitting one key on one server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyApproval {
    pub server_id: String,
    pub public_key: String,
    pub user_id: String,
    pub issued_at: String,
    pub signer: String,
    pub signature: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentStateKey {
    pub public_key: String,
    pub user_id: String,
    pub device_id: String,
    pub approvals: Option<Vec<KeyApproval>>,
}

/// The heartbeat carries fingerprints only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeysBeat {
    pub signers: Option<Vec<String>>,
    pub pending: Option<Vec<String>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_approval_rules_come_from_the_schema() {
        assert!(!KEY_APPROVAL_RULES.hashes.is_empty());
        assert!(KEY_APPROVAL_RULES.max_age_seconds > 0);
        assert!(!KEY_APPROVAL_RULES.key_types.is_empty());
        assert!(gocompat::regex::compile(&KEY_APPROVAL_RULES.key_pattern).is_ok());
        assert!(gocompat::regex::compile(&KEY_APPROVAL_RULES.fingerprint_pattern).is_ok());
        assert!(gocompat::regex::compile(&KEY_APPROVAL_RULES.server_id_pattern).is_ok());
    }
}
