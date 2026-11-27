use std::collections::HashSet;

use data::servers::{Server, ServersConfig, is_server_id};
use data::ssh_config::{Origin, alias, is_ssh_host, is_ssh_user, ssh_slug};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{FleetServer, OrganizationRef, ServerStatus};

/// What a server entry keeps of the platform's grant, as the Electron app wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerGrant {
    pub id: String,
    pub status: String,
    pub key_ready: bool,
    /// Absent from an earlier version of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<OrganizationRef>,
    pub listed: bool,
    /// Created from the platform's list rather than typed here.
    pub adopted: bool,
    pub opened: bool,
}

impl ServerGrant {
    pub fn read(server: &Server) -> Option<Self> {
        serde_json::from_value(Value::Object(server.grant.clone()?)).ok()
    }

    fn write(&self) -> Option<data::files::JsonObject> {
        match serde_json::to_value(self) {
            Ok(Value::Object(object)) => Some(object),
            _ => None,
        }
    }

    /// A suspended server is not gone: a licence comes back, and the entry has to survive the wait.
    pub fn gone(&self) -> bool {
        !self.listed || self.status == "revoked"
    }

    pub fn withdrawn(&self) -> bool {
        self.gone() || self.status == "suspended"
    }

    pub fn pending(&self) -> bool {
        !self.withdrawn() && (!self.key_ready || self.status == "enrolling")
    }

    pub fn opens(&self) -> bool {
        !(self.withdrawn() || self.pending())
    }
}

pub struct FleetMergeInput<'a> {
    pub local: &'a [Server],
    pub active: Option<&'a str>,
    pub granted: &'a [FleetServer],
    pub dismissed: &'a [String],
    pub device_key_path: &'a str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FleetMerge {
    pub config: ServersConfig,
    pub adopted: Vec<String>,
    /// Still listed, but no longer granted by the platform.
    pub withdrawn: Vec<String>,
    /// Dropped from the list: adopted entries whose grant is gone.
    pub released: Vec<String>,
    pub changed: bool,
}

fn status_name(status: ServerStatus) -> String {
    serde_json::to_value(status)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn is_ssh_fingerprint(value: &str) -> bool {
    let Some(body) = value.strip_prefix("SHA256:") else {
        return false;
    };
    let digits = body.trim_end_matches('=');

    !digits.is_empty()
        && body.len() - digits.len() <= 2
        && digits
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
}

/// What the platform hands over is written into the SSH configuration: it has to be fit for it.
fn fit_for_ssh(granted: &FleetServer) -> bool {
    granted.host.as_deref().is_none_or(is_ssh_host)
        && is_ssh_user(&granted.user)
        && granted.port >= 1
        && granted
            .host_fingerprint
            .as_deref()
            .is_none_or(is_ssh_fingerprint)
}

fn at_same_address(server: &Server, granted: &FleetServer) -> bool {
    server.origin == Origin::App
        && Some(server.host.as_str()) == granted.host.as_deref()
        && server.port == u32::from(granted.port)
}

/// A re-enrolment mints a new id for the same machine, so a stale binding falls back to the address.
fn matches(server: &Server, granted: &FleetServer, bound: bool) -> bool {
    match ServerGrant::read(server) {
        Some(grant) if bound => grant.id == granted.id,
        _ => at_same_address(server, granted),
    }
}

fn grant_of(server: &Server, granted: &FleetServer) -> ServerGrant {
    let held = ServerGrant::read(server);

    ServerGrant {
        adopted: held.as_ref().is_some_and(|grant| grant.adopted),
        id: granted.id.clone(),
        key_ready: granted.key_ready,
        listed: true,
        opened: held.as_ref().is_some_and(|grant| grant.opened),
        organization: (!granted.organization.id.is_empty()).then(|| granted.organization.clone()),
        status: status_name(granted.status),
    }
}

/// A server typed here keeps its typed address and account; only adopted ones follow the platform.
fn follow(server: &Server, granted: &FleetServer) -> Server {
    let grant = grant_of(server, granted);
    let mut followed = Server {
        grant: grant.write(),
        ..server.clone()
    };

    if !fit_for_ssh(granted) {
        return followed;
    }

    let pin = if grant.adopted {
        granted
            .host_fingerprint
            .clone()
            .or_else(|| server.host_fingerprint.clone())
    } else {
        server
            .host_fingerprint
            .clone()
            .or_else(|| granted.host_fingerprint.clone())
    };

    if pin.is_some() {
        followed.host_fingerprint = pin;
    }

    if grant.adopted {
        followed.host = granted.host.clone().unwrap_or_else(|| server.host.clone());
        followed.port = u32::from(granted.port);
        followed.user = granted.user.clone();
    }

    followed
}

fn unlisted(server: &Server) -> Server {
    match ServerGrant::read(server) {
        Some(grant) if grant.listed => Server {
            grant: ServerGrant {
                listed: false,
                ..grant
            }
            .write(),
            ..server.clone()
        },
        _ => server.clone(),
    }
}

fn ssh_name_free(slug: &str, servers: &[Server]) -> bool {
    servers
        .iter()
        .all(|server| alias(&server.ssh()) != slug && server.slug.as_deref() != Some(slug))
}

fn adopt(granted: &FleetServer, device_key_path: &str, held: &[Server]) -> Option<Server> {
    let host = granted.host.clone().filter(|_| fit_for_ssh(granted))?;
    let slug = ssh_slug(&granted.name).filter(|slug| ssh_name_free(slug, held));
    let grant = ServerGrant {
        adopted: true,
        id: granted.id.clone(),
        key_ready: granted.key_ready,
        listed: true,
        opened: false,
        organization: None,
        status: status_name(granted.status),
    };

    Some(Server {
        id: granted.id.clone(),
        name: granted.name.clone(),
        host,
        port: u32::from(granted.port),
        user: granted.user.clone(),
        origin: Origin::App,
        slug,
        key_path: Some(device_key_path.to_owned()),
        host_fingerprint: granted.host_fingerprint.clone(),
        grant: grant.write(),
    })
}

/// The fields a change is judged on, as the Electron app compared them.
fn print(server: &Server) -> String {
    let attribution = ServerGrant::read(server).map_or_else(String::new, |grant| {
        format!(
            "{},{},{},{},{},{}",
            grant.id, grant.status, grant.key_ready, grant.listed, grant.adopted, grant.opened
        )
    });

    [
        server.id.clone(),
        server.name.clone(),
        server.slug.clone().unwrap_or_default(),
        server.host.clone(),
        server.port.to_string(),
        server.user.clone(),
        format!("{:?}", server.origin),
        server.key_path.clone().unwrap_or_default(),
        server.host_fingerprint.clone().unwrap_or_default(),
        attribution,
    ]
    .join("\u{1f}")
}

/// The app clears the entries it wrote; one typed here keeps its place, grant or no grant.
fn released(server: &Server) -> bool {
    ServerGrant::read(server).is_some_and(|grant| grant.adopted && grant.gone())
}

pub fn merge_fleet(input: &FleetMergeInput<'_>) -> FleetMerge {
    let granted: Vec<&FleetServer> = input
        .granted
        .iter()
        .filter(|candidate| is_server_id(&candidate.id))
        .collect();
    let carried: HashSet<&str> = granted
        .iter()
        .map(|candidate| candidate.id.as_str())
        .collect();
    let declined: HashSet<&str> = input.dismissed.iter().map(String::as_str).collect();
    let mut claimed: HashSet<String> = HashSet::new();

    let kept: Vec<Server> = input
        .local
        .iter()
        .map(|server| {
            let bound =
                ServerGrant::read(server).is_some_and(|grant| carried.contains(grant.id.as_str()));
            let found = granted.iter().find(|candidate| {
                !claimed.contains(&candidate.id) && matches(server, candidate, bound)
            });

            match found {
                Some(candidate) => {
                    claimed.insert(candidate.id.clone());
                    follow(server, candidate)
                }
                None => unlisted(server),
            }
        })
        .collect();

    let gone: Vec<String> = kept
        .iter()
        .filter(|server| released(server))
        .map(|server| server.id.clone())
        .collect();
    let mut servers: Vec<Server> = kept
        .into_iter()
        .filter(|server| !released(server))
        .collect();
    let mut fresh = Vec::new();

    for candidate in &granted {
        if claimed.contains(&candidate.id) || declined.contains(candidate.id.as_str()) {
            continue;
        }

        if let Some(adopted) = adopt(candidate, input.device_key_path, &servers) {
            fresh.push(adopted.id.clone());
            servers.push(adopted);
        }
    }

    let before: Vec<String> = input.local.iter().map(print).collect();
    let after: Vec<String> = servers.iter().map(print).collect();
    let held: Vec<String> = input
        .dismissed
        .iter()
        .filter(|id| carried.contains(id.as_str()))
        .cloned()
        .collect();
    let driven = match input.active {
        Some(active) if servers.iter().any(|server| server.id == active) => Some(active.to_owned()),
        _ => servers.first().map(|server| server.id.clone()),
    };
    let withdrawn = servers
        .iter()
        .filter(|server| ServerGrant::read(server).is_some_and(|grant| grant.withdrawn()))
        .map(|server| server.id.clone())
        .collect();

    FleetMerge {
        changed: before != after
            || driven.as_deref() != input.active
            || held.len() != input.dismissed.len(),
        config: ServersConfig {
            active: driven,
            dismissed: held,
            servers,
        },
        adopted: fresh,
        withdrawn,
        released: gone,
    }
}
