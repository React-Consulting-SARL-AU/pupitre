use std::time::Duration;

use serde_json::Value;

use crate::schema::{
    COMMAND_TIMEOUTS_MS, DEFAULT_TIMEOUT_MS, FOLLOW_LIMIT_MS, FOLLOW_TIMEOUT_MS, LIMITED_COMMANDS,
    PRIVILEGE_FLAGS, PRIVILEGE_UNPROTECTS,
};

pub use crate::schema::{
    CREDENTIAL_COMMANDS, FILES_COMMANDS, FOLLOW_COMMANDS, MIGRATION_COMMANDS, REMOVAL_COMMANDS,
    RESTRICTED_COMMANDS, RESUMABLE_COMMANDS, UNENROLLED_COMMANDS, WORK_ABOVE_MS, WORK_COMMANDS,
};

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

pub const FOLLOW_LIMIT: Duration = Duration::from_millis(FOLLOW_LIMIT_MS);

/// The agent ended the follow at its limit, so a new one picks it up; one that ended sooner is not reopened.
pub fn follow_ran_its_course(lasted: Duration) -> bool {
    lasted >= FOLLOW_LIMIT
}

/// A followed journal runs until the agent ends it, far past its command's own timeout.
pub fn call_timeout(command: &str, params: Option<&Value>) -> Duration {
    let follows = params
        .and_then(|params| params.get("follow"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if follows && FOLLOW_COMMANDS.contains(&command) {
        return Duration::from_millis(FOLLOW_TIMEOUT_MS);
    }

    timeout_of(command)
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

fn at<'a>(params: Option<&'a Value>, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(params?, |value, key| value.get(key))
}

// A downgrade runs a signed but known-faulty agent as root, and a dev agent must not open a project to the web.
pub fn requires_privilege(command: &str, params: Option<&Value>) -> bool {
    if needs_privilege(command) {
        return true;
    }

    let unprotected = PRIVILEGE_UNPROTECTS
        .iter()
        .any(|(escalating, path)| *escalating == command && unprotects(at(params, path)));
    let flagged = PRIVILEGE_FLAGS.iter().any(|(escalating, path)| {
        *escalating == command && at(params, path) == Some(&Value::Bool(true))
    });

    unprotected || flagged
}
