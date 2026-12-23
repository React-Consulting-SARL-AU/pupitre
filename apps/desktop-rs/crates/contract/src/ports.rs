//! What a server's snapshot reserves, port by port: the Ports page and the app's `port_list` read the same rows.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::schema::PORT_SPAN_DEFAULT;
use crate::{Process, ProcessState, Project, Service, ServiceState};

const FIRST_PORT: u16 = 3000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum PortState {
    Process(ProcessState),
    Service(ServiceState),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PortAddress {
    pub port: u16,
    pub url: String,
}

/// One reservation; the server's own `port_list` answers the same shape.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReservedPort {
    pub port: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    /// The route's label, for a port the process declares outside its own span.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub state: PortState,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<PortAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shares_with: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct PortSpan {
    pub port: u16,
    pub last_port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReservedPorts {
    pub ports: Vec<ReservedPort>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_free: Option<PortSpan>,
}

impl ReservedPort {
    pub fn last(&self) -> u16 {
        self.last_port.unwrap_or(self.port)
    }

    pub fn in_conflict(&self) -> bool {
        self.held_by.is_some() || self.shares_with.is_some()
    }

    fn meets(&self, other: &Self) -> bool {
        self.port <= other.last() && other.port <= self.last()
    }

    /// The name another reservation says of this one: `project/process`, or the service's.
    pub fn holder(&self) -> String {
        match (&self.project, &self.process) {
            (Some(project), Some(process)) => format!("{project}/{process}"),
            _ => self.name.clone().unwrap_or_default(),
        }
    }
}

pub fn reserved_ports(projects: &[Project], services: &[Service]) -> ReservedPorts {
    let mut ports: Vec<ReservedPort> = projects
        .iter()
        .flat_map(|project| {
            project
                .processes
                .iter()
                .flat_map(|process| of_process(&project.name, process))
        })
        .chain(services.iter().filter_map(of_service))
        .collect();

    ports.sort_by_key(|one| (one.port, one.holder()));

    let overlaps: Vec<Option<String>> = ports
        .iter()
        .map(|one| {
            ports
                .iter()
                .find(|other| other.holder() != one.holder() && one.meets(other))
                .map(ReservedPort::holder)
        })
        .collect();

    for (one, shares_with) in ports.iter_mut().zip(overlaps) {
        one.shares_with = shares_with;
    }

    let next_free = next_free(&ports);

    ReservedPorts { ports, next_free }
}

fn of_process(project: &str, process: &Process) -> Vec<ReservedPort> {
    let last = process
        .port
        .saturating_add(process.port_span.unwrap_or(1).max(1) - 1);
    let within = |port: u16| (process.port..=last).contains(&port);
    let address = |route: &crate::Route| {
        route
            .hostname
            .as_ref()
            .filter(|hostname| !hostname.is_empty())
            .map(|hostname| PortAddress {
                port: route.port,
                url: format!("https://{hostname}"),
            })
    };

    let held = ReservedPort {
        port: process.port,
        last_port: (last > process.port).then_some(last),
        project: Some(project.to_owned()),
        process: Some(process.id.clone()),
        route: None,
        service: None,
        name: None,
        state: PortState::Process(process.state),
        addresses: process
            .routes
            .iter()
            .filter(|route| within(route.port))
            .filter_map(address)
            .collect(),
        held_by: process.held_by.clone(),
        shares_with: None,
    };
    let apart = process
        .routes
        .iter()
        .filter(|route| !within(route.port))
        .map(|route| ReservedPort {
            port: route.port,
            last_port: None,
            route: Some(route.label.clone()),
            addresses: address(route).into_iter().collect(),
            held_by: None,
            ..held.clone()
        });

    std::iter::once(held.clone()).chain(apart).collect()
}

fn of_service(service: &Service) -> Option<ReservedPort> {
    Some(ReservedPort {
        port: service.port?,
        last_port: None,
        project: None,
        process: None,
        route: None,
        service: Some(service.id.clone()),
        name: Some(service.name.clone()),
        state: PortState::Service(service.state),
        addresses: Vec::new(),
        held_by: None,
        shares_with: None,
    })
}

fn next_free(ports: &[ReservedPort]) -> Option<PortSpan> {
    let taken: BTreeSet<u16> = ports.iter().flat_map(|one| one.port..=one.last()).collect();
    let more = u16::try_from(PORT_SPAN_DEFAULT.max(1) - 1).ok()?;

    (FIRST_PORT..=u16::MAX - more)
        .find(|first| taken.range(*first..=first + more).next().is_none())
        .map(|port| PortSpan {
            port,
            last_port: port + more,
        })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn process(id: &str, port: u16, extra: Value) -> Value {
        let mut process = json!({
            "id": id, "pkgmgr": "bun", "host": "127.0.0.1", "port": port, "cmd": "bun run dev",
            "dir": "", "path": "/srv", "routes": [], "state": "online",
        });

        for (key, value) in extra.as_object().into_iter().flatten() {
            process[key] = value.clone();
        }

        process
    }

    fn project(name: &str, processes: Vec<Value>) -> Project {
        serde_json::from_value(json!({
            "name": name, "dir": name, "path": "/srv", "processes": processes, "state": "online",
        }))
        .unwrap_or_else(|error| panic!("{error}"))
    }

    fn service(id: &str, port: Option<u16>) -> Service {
        serde_json::from_value(
            json!({ "id": id, "name": "Redis", "state": "stopped", "port": port }),
        )
        .unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn every_reservation_is_listed_by_number_with_what_holds_it() {
        let web = process(
            "web",
            3000,
            json!({
                "port_span": 10,
                "held_by": "blog",
                "routes": [
                    { "label": "web", "port": 3000, "hostname": "shop.example.org" },
                    { "label": "docs", "port": 4000 },
                ],
            }),
        );
        let listed = reserved_ports(
            &[project("shop", vec![web])],
            &[
                service("db.redis", Some(3500)),
                service("runtime.node", None),
            ],
        );

        assert_eq!(
            serde_json::to_value(&listed).unwrap_or_default(),
            json!({
                "ports": [
                    {
                        "port": 3000, "last_port": 3009, "project": "shop", "process": "web",
                        "state": "online", "held_by": "blog",
                        "addresses": [{ "port": 3000, "url": "https://shop.example.org" }],
                    },
                    { "port": 3500, "service": "db.redis", "name": "Redis", "state": "stopped" },
                    { "port": 4000, "project": "shop", "process": "web", "route": "docs", "state": "online" },
                ],
                "next_free": { "port": 3010, "last_port": 3019 },
            })
        );
    }

    #[test]
    fn two_reservations_that_meet_name_each_other() {
        let listed = reserved_ports(
            &[
                project(
                    "shop",
                    vec![process("web", 3000, json!({ "port_span": 10 }))],
                ),
                project("blog", vec![process("web", 3005, json!({}))]),
            ],
            &[],
        );

        assert_eq!(listed.ports[0].shares_with.as_deref(), Some("blog/web"));
        assert_eq!(listed.ports[1].shares_with.as_deref(), Some("shop/web"));
        assert!(listed.ports.iter().all(ReservedPort::in_conflict));
    }

    #[test]
    fn a_span_at_the_very_end_stops_at_the_last_port() {
        let listed = reserved_ports(
            &[project(
                "shop",
                vec![process("web", 65_530, json!({ "port_span": 10 }))],
            )],
            &[],
        );

        assert_eq!(listed.ports[0].last_port, Some(65_535));
    }
}
