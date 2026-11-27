use std::time::Duration;

use serde_json::Value;

use crate::schema::{COMMAND_TIMEOUTS_MS, DEFAULT_TIMEOUT_MS, LIMITED_COMMANDS};

pub use crate::schema::{MIGRATION_COMMANDS, RESTRICTED_COMMANDS, UNENROLLED_COMMANDS};

pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(DEFAULT_TIMEOUT_MS);

fn definition_of(command: &str, suffix: &str) -> String {
    let mut name: String = command
        .split(['.', '_'])
        .map(|part| {
            let mut letters = part.chars();
            letters
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + letters.as_str())
                .unwrap_or_default()
        })
        .collect();

    name.push_str(suffix);
    name
}

/// The params as the schema reads them, or `None` for a command the schema does not name.
pub fn checked_params(command: &str, params: Value) -> Option<Result<Value, serde_json::Error>> {
    crate::schema::params_of(&definition_of(command, "Params"), params)
}

/// The result as the schema reads it, or `None` for a command the schema gives no result.
pub fn checked_result(command: &str, result: Value) -> Option<Result<Value, serde_json::Error>> {
    crate::schema::result_of(&definition_of(command, "Result"), result)
}

pub fn timeout_of(command: &str) -> Duration {
    COMMAND_TIMEOUTS_MS
        .iter()
        .find(|(name, _)| *name == command)
        .map_or(DEFAULT_TIMEOUT, |(_, millis)| {
            Duration::from_millis(*millis)
        })
}

// Reachable by anything running as `dev`: a command stays privileged until it is listed as limited.
pub fn needs_privilege(command: &str) -> bool {
    !LIMITED_COMMANDS.contains(&command)
}

fn unprotects(value: Option<&Value>) -> bool {
    let Some(Value::Object(carrier)) = value else {
        return false;
    };

    let processes = carrier.get("processes").and_then(Value::as_array);

    carrier.get("protected") == Some(&Value::Bool(false))
        || processes.is_some_and(|list| list.iter().any(|process| unprotects(Some(process))))
}

// A downgrade runs a signed but known-faulty agent as root, and a dev agent must not open a project to the web.
pub fn requires_privilege(command: &str, params: Option<&Value>) -> bool {
    if needs_privilege(command) {
        return true;
    }

    match command {
        "project.add" => unprotects(params),
        "project.update" => unprotects(params.and_then(|params| params.get("patch"))),
        "agent.upgrade" => {
            params.and_then(|params| params.get("allow_downgrade")) == Some(&Value::Bool(true))
        }
        _ => false,
    }
}
