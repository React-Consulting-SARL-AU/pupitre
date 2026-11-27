use contract::commands::checked_params;
use serde_json::{Value, json};

/// Allow-list: a new protocol command stays refused for screens until one needs it.
pub const SCREEN_COMMANDS: [&str; 29] = [
    "snapshot",
    "processes.list",
    "process.kill",
    "sessions.clean",
    "reboot",
    "project.detect",
    "module.config",
    "uninstall",
    "service.start",
    "service.stop",
    "service.restart",
    "db.dump",
    "db.import",
    "db.shell",
    "fs.list",
    "fs.stat",
    "fs.read",
    "fs.write",
    "fs.mkdir",
    "fs.rename",
    "fs.remove",
    "tunnel.status",
    "tunnel.sync",
    "access.list",
    "access.update",
    "backup.status",
    "backup.contents",
    "backup.run",
    "backup.delete",
];

/// Their results hold a credential, read only through the services screens' own path.
pub const CREDENTIAL_COMMANDS: [&str; 3] = ["service.status", "db.url", "service.secret"];

const SERVICE_COMMANDS: [&str; 3] = ["service.start", "service.stop", "service.restart"];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GateRefusal {
    #[error("no server by that name in this computer's list")]
    UnknownServer,
    #[error("{cmd} is not a protocol command")]
    UnknownCommand { cmd: String },
    #[error("{cmd} is not open to screens")]
    NotForScreens { cmd: String },
    #[error("the parameters of {cmd} are not the contract's")]
    InvalidParams { cmd: String },
    #[error("{cmd} answers with a credential")]
    Credential { cmd: String },
    #[error("secrets never ride a screen's call to {cmd}")]
    Secret { cmd: String },
    #[error("the last snapshot names no service {service}")]
    UnknownService { service: String },
}

impl GateRefusal {
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownCommand { .. } => "unknown_command",
            Self::UnknownService { .. } => "service_not_found",
            _ => "bad_request",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheckedCall {
    pub server: String,
    pub cmd: String,
    pub params: Value,
}

/// What the gate reads from this computer: the server list, and the services the last snapshot declared.
pub trait GateFacts {
    fn knows(&self, server: &str) -> bool;
    fn declares_service(&self, server: &str, id: &str) -> bool;
}

pub fn checked_call(
    server: &str,
    cmd: &str,
    params: Option<Value>,
    facts: &dyn GateFacts,
) -> Result<CheckedCall, GateRefusal> {
    if !facts.knows(server) {
        return Err(GateRefusal::UnknownServer);
    }

    let named = || cmd.to_owned();
    let params = checked_params(cmd, params.unwrap_or_else(|| json!({})))
        .ok_or_else(|| GateRefusal::UnknownCommand { cmd: named() })?;

    if !SCREEN_COMMANDS.contains(&cmd) {
        return Err(GateRefusal::NotForScreens { cmd: named() });
    }

    let params = params.map_err(|_| GateRefusal::InvalidParams { cmd: named() })?;

    if CREDENTIAL_COMMANDS.contains(&cmd) {
        return Err(GateRefusal::Credential { cmd: named() });
    }

    if params.get("secrets_stdin") == Some(&Value::Bool(true)) {
        return Err(GateRefusal::Secret { cmd: named() });
    }

    if SERVICE_COMMANDS.contains(&cmd) {
        let service = params.get("id").and_then(Value::as_str);

        if !service.is_some_and(|id| facts.declares_service(server, id)) {
            return Err(GateRefusal::UnknownService {
                service: service.unwrap_or_default().to_owned(),
            });
        }
    }

    Ok(CheckedCall {
        server: server.to_owned(),
        cmd: named(),
        params,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Facts;

    impl GateFacts for Facts {
        fn knows(&self, server: &str) -> bool {
            server == "srv"
        }

        fn declares_service(&self, _server: &str, id: &str) -> bool {
            id == "db.postgres"
        }
    }

    fn check(server: &str, cmd: &str, params: Value) -> Result<CheckedCall, GateRefusal> {
        checked_call(server, cmd, Some(params), &Facts)
    }

    #[test]
    fn every_screen_command_has_its_params_in_the_schema() {
        for cmd in SCREEN_COMMANDS {
            assert!(checked_params(cmd, json!({})).is_some(), "{cmd}");
        }
    }

    #[test]
    fn a_declared_service_on_a_known_server_passes() {
        let call = check("srv", "service.restart", json!({ "id": "db.postgres" }));

        assert_eq!(
            call.map(|call| call.params["id"].clone()),
            Ok(json!("db.postgres"))
        );
    }

    #[test]
    fn every_refusal_names_its_reason() {
        assert_eq!(
            check("other", "snapshot", json!({})),
            Err(GateRefusal::UnknownServer)
        );
        assert_eq!(
            check("srv", "no.such", json!({})).map_err(|refusal| refusal.code()),
            Err("unknown_command")
        );
        assert_eq!(
            check("srv", "install", json!({ "modules": [] })),
            Err(GateRefusal::NotForScreens {
                cmd: "install".to_owned()
            })
        );
        assert_eq!(
            check("srv", "service.start", json!({})),
            Err(GateRefusal::InvalidParams {
                cmd: "service.start".to_owned()
            })
        );
        assert_eq!(
            check("srv", "service.stop", json!({ "id": "db.mysql" })),
            Err(GateRefusal::UnknownService {
                service: "db.mysql".to_owned()
            })
        );
    }
}
