use std::collections::BTreeSet;

use contract::{Project, ProjectProcess, ServiceStatus};
use serde::Serialize;

const FIRST_PORT: i64 = 3000;
const LAST_PORT: i64 = 65_535;

/// One reservation, a project's process or a service; the app's port_list answers the same shape.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Reserved {
    pub port: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_port: Option<i64>,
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
    pub state: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<Address>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shares_with: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Address {
    pub port: i64,
    pub url: String,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Span {
    pub port: i64,
    pub last_port: i64,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Ports {
    pub ports: Vec<Reserved>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_free: Option<Span>,
}

impl Reserved {
    fn last(&self) -> i64 {
        self.last_port.unwrap_or(self.port)
    }

    fn meets(&self, other: &Reserved) -> bool {
        self.port <= other.last() && other.port <= self.last()
    }

    fn holder(&self) -> String {
        match (&self.project, &self.process) {
            (Some(project), Some(process)) => format!("{project}/{process}"),
            _ => self.name.clone().unwrap_or_default(),
        }
    }
}

pub fn reserved(projects: &[Project], services: &[ServiceStatus]) -> Ports {
    let mut ports: Vec<Reserved> = projects
        .iter()
        .flat_map(|project| project.processes.iter().flatten().flat_map(|process| of_process(&project.name, process)))
        .chain(services.iter().filter(|service| service.port > 0).map(|service| Reserved {
            port: service.port,
            service: Some(service.id.clone()),
            name: Some(service.name.clone()),
            state: spelled(&service.state),
            ..Reserved::default()
        }))
        .collect();

    ports.sort_by_key(|one| (one.port, one.holder()));

    let overlaps: Vec<Option<String>> = ports
        .iter()
        .map(|one| ports.iter().find(|other| other.holder() != one.holder() && one.meets(other)).map(Reserved::holder))
        .collect();
    for (one, shares_with) in ports.iter_mut().zip(overlaps) {
        one.shares_with = shares_with;
    }

    let next_free = next_free(&ports, contract::PROJECT_RULES.port_span_default.max(1));

    Ports { ports, next_free }
}

fn of_process(project: &str, process: &ProjectProcess) -> Vec<Reserved> {
    let last = process.port + process.port_span.max(1) - 1;
    let within = |port: i64| (process.port..=last).contains(&port);

    let named = |route: &contract::Route| {
        (!route.hostname.is_empty()).then(|| Address { port: route.port, url: format!("https://{}", route.hostname) })
    };
    let held = Reserved {
        port: process.port,
        last_port: (last > process.port).then_some(last),
        project: Some(project.to_string()),
        process: Some(process.id.clone()),
        state: spelled(&process.state),
        addresses: process.routes.iter().flatten().filter(|route| within(route.port)).filter_map(named).collect(),
        held_by: (!process.held_by.is_empty()).then(|| process.held_by.clone()),
        ..Reserved::default()
    };

    let apart = process.routes.iter().flatten().filter(|route| !within(route.port)).map(|route| Reserved {
        port: route.port,
        last_port: None,
        route: Some(route.label.clone()),
        addresses: named(route).into_iter().collect(),
        held_by: None,
        ..held.clone()
    });

    std::iter::once(held.clone()).chain(apart).collect()
}

fn next_free(ports: &[Reserved], span: i64) -> Option<Span> {
    let taken: BTreeSet<i64> = ports.iter().flat_map(|one| one.port..=one.last()).collect();

    (FIRST_PORT..=LAST_PORT - span + 1)
        .find(|first| taken.range(*first..first + span).next().is_none())
        .map(|port| Span { port, last_port: port + span - 1 })
}

fn spelled<T: Serialize>(state: &T) -> String {
    serde_json::to_value(state).ok().and_then(|state| state.as_str().map(str::to_string)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use contract::{ProcessState, Route, ServiceState};

    use super::*;

    fn process(id: &str, port: i64, span: i64) -> ProjectProcess {
        ProjectProcess { id: id.into(), port, port_span: span, state: ProcessState::Online, ..ProjectProcess::default() }
    }

    fn project(name: &str, processes: Vec<ProjectProcess>) -> Project {
        Project { name: name.into(), processes: Some(processes), ..Project::default() }
    }

    #[test]
    fn every_reservation_is_listed_by_number_with_what_holds_it() {
        let web = ProjectProcess {
            routes: Some(vec![
                Route { label: "web".into(), port: 3000, hostname: "shop.example.org".into() },
                Route { label: "docs".into(), port: 4000, ..Route::default() },
            ]),
            held_by: "blog".into(),
            ..process("web", 3000, 10)
        };
        let services = [ServiceStatus {
            id: "db.redis".into(),
            name: "Redis".into(),
            port: 3500,
            state: ServiceState::Stopped,
            ..ServiceStatus::default()
        }];

        let listed = reserved(&[project("shop", vec![web])], &services);

        assert_eq!(
            listed.ports.iter().map(|one| (one.port, one.last_port)).collect::<Vec<_>>(),
            [(3000, Some(3009)), (3500, None), (4000, None)]
        );
        assert_eq!(listed.ports[0].addresses, [Address { port: 3000, url: "https://shop.example.org".into() }]);
        assert_eq!((listed.ports[0].state.as_str(), listed.ports[0].held_by.as_deref()), ("online", Some("blog")));
        assert_eq!((listed.ports[1].service.as_deref(), listed.ports[1].state.as_str()), (Some("db.redis"), "stopped"));
        assert_eq!((listed.ports[2].route.as_deref(), listed.ports[2].held_by.as_deref()), (Some("docs"), None));
        assert_eq!(listed.next_free, Some(Span { port: 3010, last_port: 3019 }));
    }

    #[test]
    fn two_reservations_that_meet_name_each_other() {
        let listed = reserved(
            &[project("shop", vec![process("web", 3000, 10)]), project("blog", vec![process("web", 3005, 1)]), project("lib", vec![])],
            &[],
        );

        assert_eq!(listed.ports[0].shares_with.as_deref(), Some("blog/web"));
        assert_eq!(listed.ports[1].shares_with.as_deref(), Some("shop/web"));
        assert_eq!(listed.next_free, Some(Span { port: 3010, last_port: 3019 }));
    }
}
