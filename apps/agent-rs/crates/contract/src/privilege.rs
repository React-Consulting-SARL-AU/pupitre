use std::sync::LazyLock;

use gocompat::json::Value;

use crate::enumeration;

static LIMITED_COMMANDS: LazyLock<Vec<String>> = LazyLock::new(|| enumeration("LimitedCommands"));

/// What `pupitred serve` refuses without --privileged, the session sudo opens for dev without a password.
/// An agent running as dev must not open a project to the web on its own.
pub fn requires_privilege(cmd: &str, params: &Value) -> bool {
    if !LIMITED_COMMANDS.iter().any(|limited| limited == cmd) {
        return true;
    }

    match cmd {
        "project.add" => unprotects(params),
        "project.update" => unprotects(&params["patch"]),
        "agent.upgrade" => params["allow_downgrade"].as_bool() == Some(true),
        _ => false,
    }
}

fn unprotects(value: &Value) -> bool {
    let Value::Object(object) = value else {
        return false;
    };

    if object.get("protected").and_then(Value::as_bool) == Some(false) {
        return true;
    }

    object.get("processes").and_then(Value::as_array).is_some_and(|processes| processes.iter().any(unprotects))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_a_session_without_the_password_answers_comes_from_the_contract() {
        for cmd in ["hello", "snapshot", "project.up", "fs.write", "service.restart", "agent.upgrade", "agent.migrate"] {
            assert!(!requires_privilege(cmd, &json!({})), "{cmd} must answer without a password");
        }

        for cmd in [
            "install",
            "install.check",
            "upgrade",
            "uninstall",
            "harden",
            "harden.sudo",
            "service.secret",
            "db.drop",
            "db.dump",
            "db.import",
            "backup.run",
            "backup.restore.setup",
            "enroll",
            "keys.trust",
            "reboot",
        ] {
            assert!(requires_privilege(cmd, &json!({})), "{cmd} must wait for the privileged session");
        }
    }

    #[test]
    fn a_command_the_list_does_not_name_is_privileged() {
        assert!(requires_privilege("db.drop", &Value::Null));
    }

    #[test]
    fn opening_a_project_to_the_web_waits_for_the_privileged_session() {
        let cases = [
            ("project.add", json!({"name":"shop"}), false),
            ("project.add", json!({"name":"shop","protected":false}), true),
            ("project.add", json!({"name":"shop","processes":[{"id":"hooks","protected":false}]}), true),
            ("project.update", json!({"name":"shop","patch":{"protected":true,"processes":[{"id":"web"}]}}), false),
            ("project.update", json!({"name":"shop","patch":{"protected":false}}), true),
            ("project.update", json!({"name":"shop","patch":{"processes":[{"id":"web","protected":false}]}}), true),
        ];

        for (cmd, params, privileged) in cases {
            assert_eq!(requires_privilege(cmd, &params), privileged, "{cmd} {params}");
        }

        for cmd in ["access.list", "access.create", "access.update", "access.revoke"] {
            assert!(requires_privilege(cmd, &json!({})));
        }
    }

    #[test]
    fn a_downgrade_waits_for_the_privileged_session() {
        assert!(requires_privilege("agent.upgrade", &json!({"version":"1.0.0","allow_downgrade":true})));
        assert!(!requires_privilege("agent.upgrade", &json!({"allow_downgrade":false})));
    }
}
