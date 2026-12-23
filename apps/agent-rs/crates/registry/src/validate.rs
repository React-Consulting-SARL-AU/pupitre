use std::collections::{BTreeMap, BTreeSet};

use contract::{ErrorCode, PACKAGE_MANAGERS, Remedy};
use i18n::t;
use sys::Context;

use crate::conf::compose;
use crate::naming::{Naming, distinct};
use crate::{
    BRANCH, DIR, FIRST_PORT, File, HOSTNAME, HOSTNAME_MAX, LABEL, LABEL_MAX, LAST_PORT, LOCALHOST, LOOPBACK, NAME, Process, Project,
    ROOT_DIR, Route, SUBDOMAIN, SUBDOMAIN_MAX, clean, port_span_max, value,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteRequest {
    pub label: String,
    pub port: i64,
    pub subdomain: String,
    pub hostname: String,
}

/// A whole hostname is taken as is here, without affixes; validate_routes still requires it under the machine's domain.
pub fn resolve_routes(domain: &str, naming: &Naming, requests: &[RouteRequest]) -> Result<Vec<Route>, protocol::Error> {
    let mut routes = Vec::with_capacity(requests.len());

    for request in requests {
        let mut route = Route { label: request.label.clone(), port: request.port, hostname: request.hostname.clone() };

        if !request.subdomain.is_empty() {
            if !request.hostname.is_empty() {
                return Err(bad(t!("registry.route.both", &request.label), t!("registry.route.both.fix")));
            }

            if domain.is_empty() {
                return Err(bad(t!("registry.route.noDomain", &request.subdomain), t!("registry.route.noDomain.fix")));
            }

            if request.subdomain.len() > SUBDOMAIN_MAX || !SUBDOMAIN.is_match(&request.subdomain) {
                return Err(bad(t!("registry.sub.invalid", &request.subdomain), t!("registry.sub.invalid.fix")));
            }

            route.hostname = compose(&naming.affixed(&request.subdomain)?, domain);
        }

        routes.push(route);
    }

    Ok(routes)
}

impl File {
    pub(crate) fn validate(&self, ctx: &dyn Context, project: &Project, rewritten: &str) -> Result<(), protocol::Error> {
        if !NAME.is_match(&project.name) {
            return Err(bad(t!("registry.name.invalid", &project.name), t!("registry.name.invalid.fix")));
        }

        if !valid_dir(&project.dir) {
            return Err(bad(t!("registry.dir.invalid", &project.dir), t!("registry.dir.invalid.fix", self.paths.resolved().projects)));
        }

        let branch = value(&project.branch);
        if !branch.is_empty() && !BRANCH.is_match(&branch) {
            return Err(bad(t!("registry.branch.invalid", &branch), t!("registry.branch.invalid.fix")));
        }

        let mut ids = BTreeSet::new();
        let mut held: BTreeMap<i64, &str> = BTreeMap::new();

        for process in &project.processes {
            self.validate_process(ctx, process)?;

            if !ids.insert(process.id.as_str()) {
                return Err(bad(t!("registry.process.duplicate", &process.id), t!("registry.process.duplicate.fix")));
            }

            for port in process.ports() {
                if let Some(other) = held.get(&port) {
                    return Err(bad(t!("registry.port.shared", port, *other, &process.id), t!("registry.port.shared.fix")));
                }

                held.insert(port, &process.id);
            }
        }

        if let Some(naming) = &project.naming {
            naming.validate()?;
        }

        self.check_unique(ctx, project, rewritten)
    }

    /// Affixes can bring two routes of the project itself to one name.
    pub(crate) fn check_affixed(&self, ctx: &dyn Context, project: &Project) -> Result<(), protocol::Error> {
        if project.affixes(&Naming::of_server(ctx)).is_empty() {
            return Ok(());
        }

        distinct(&project.processes)
    }

    /// A folder that holds another project, or sits inside one, never moves alone: it would carry that project's files away.
    pub(crate) fn movable(&self, current: &Project, dir: &str) -> Result<(), protocol::Error> {
        if same_dir(&current.dir, dir) {
            return Ok(());
        }

        if dir.len() > contract::PROJECT_RULES.dir_max || !DIR.is_match(dir) {
            return Err(bad(t!("registry.dir.unfit", dir), t!("registry.dir.unfit.fix")));
        }

        if clean(&current.dir) == ROOT_DIR {
            return Err(bad(t!("registry.dir.root", &current.name), t!("registry.dir.root.fix")));
        }

        if holds(&current.dir, dir) {
            return Err(bad(t!("registry.dir.inside", dir, &current.name), t!("registry.dir.inside.fix")));
        }

        for other in self.projects.iter().filter(|other| other.name != current.name && clean(&other.dir) != ROOT_DIR) {
            if overlap(&other.dir, &current.dir) {
                return Err(bad(t!("registry.dir.entangled", &current.name, &other.name), t!("registry.dir.entangled.fix", &other.name)));
            }

            if !same_dir(&other.dir, dir) && overlap(&other.dir, dir) {
                return Err(bad(t!("registry.dir.overlaps", dir, &other.name), t!("registry.dir.overlaps.fix")));
            }
        }

        Ok(())
    }

    fn validate_process(&self, ctx: &dyn Context, process: &Process) -> Result<(), protocol::Error> {
        if process.id.len() > LABEL_MAX || !LABEL.is_match(&process.id) {
            return Err(bad(t!("registry.process.id.invalid", &process.id), t!("registry.process.id.invalid.fix")));
        }

        if process.dir != ROOT_DIR && !valid_dir(&process.dir) {
            return Err(bad(t!("registry.process.dir.invalid", &process.id, &process.dir), t!("registry.process.dir.invalid.fix")));
        }

        if process.port_span < 1 || process.port_span > port_span_max() {
            return Err(bad(t!("registry.span.invalid", &process.id, process.port_span), t!("registry.span.invalid.fix", port_span_max())));
        }

        for port in process.ports() {
            if !(1024..=LAST_PORT).contains(&port) {
                let free = self.free_span(FIRST_PORT, process.port_span, &sys::net::listening(ctx).0);

                return Err(bad(t!("registry.port.invalid", port), t!("registry.port.invalid.fix", LAST_PORT, free)));
            }
        }

        if !PACKAGE_MANAGERS.contains(&process.pkgmgr.as_str()) {
            return Err(bad(
                t!("registry.pkgmgr.unknown", &process.pkgmgr),
                t!("registry.pkgmgr.unknown.fix", PACKAGE_MANAGERS.join(", ")),
            ));
        }

        if process.cmd.is_empty() {
            return Err(bad(t!("registry.cmd.empty"), t!("registry.cmd.empty.fix")));
        }

        if process.host != LOOPBACK && !LOCALHOST.is_match(&process.host) {
            return Err(bad(t!("registry.host.invalid", &process.host), t!("registry.host.invalid.fix")));
        }

        self.validate_routes(&process.routes)
    }

    fn validate_routes(&self, routes: &[Route]) -> Result<(), protocol::Error> {
        let mut labels = BTreeSet::new();

        for route in routes {
            if route.label.len() > LABEL_MAX || !LABEL.is_match(&route.label) {
                return Err(bad(t!("registry.route.label.invalid", &route.label), t!("registry.route.label.invalid.fix")));
            }

            if !labels.insert(route.label.as_str()) {
                return Err(bad(t!("registry.route.label.duplicate", &route.label), t!("registry.route.label.duplicate.fix")));
            }

            if route.hostname.is_empty() {
                continue;
            }

            if route.hostname.len() > HOSTNAME_MAX || !HOSTNAME.is_match(&route.hostname) {
                return Err(bad(t!("registry.hostname.invalid", &route.hostname), t!("registry.hostname.invalid.fix")));
            }

            if self.domain.is_empty() || !route.hostname.ends_with(&format!(".{}", self.domain)) {
                return Err(bad(
                    t!("registry.hostname.foreign", &route.hostname, &self.domain),
                    t!("registry.hostname.foreign.fix", &self.domain),
                ));
            }
        }

        Ok(())
    }

    fn check_unique(&self, ctx: &dyn Context, project: &Project, rewritten: &str) -> Result<(), protocol::Error> {
        for existing in &self.projects {
            if existing.name == rewritten {
                continue;
            }

            if existing.name == project.name {
                return Err(bad(t!("registry.project.declared", &project.name), t!("registry.project.declared.fix")));
            }

            if same_dir(&existing.dir, &project.dir) {
                return Err(bad(t!("registry.dir.declared", &project.dir, &existing.name), t!("registry.dir.declared.fix")));
            }

            let held: BTreeSet<i64> = existing.ports().into_iter().collect();
            if let Some(port) = project.ports().into_iter().find(|port| held.contains(port)) {
                return Err(self.port_taken(ctx, project, port, existing));
            }

            let names: BTreeSet<String> = existing.hostnames().into_iter().collect();
            if let Some(name) = project.hostnames().into_iter().find(|name| names.contains(name)) {
                return Err(bad(t!("registry.hostname.taken", &name, &existing.name), t!("registry.hostname.taken.fix")));
            }
        }

        Ok(())
    }

    /// A port of a span asks room for the whole span, from its main port on.
    fn port_taken(&self, ctx: &dyn Context, project: &Project, port: i64, existing: &Project) -> protocol::Error {
        let (from, span) = project
            .processes
            .iter()
            .rev()
            .find(|process| process.spans(port))
            .map_or((port, 1), |process| (process.port, process.port_span));

        let free = self.free_span(from, span, &sys::net::listening(ctx).0);

        let failure = protocol::Error::new(ErrorCode::BadRequest, t!("registry.port.taken", port, &existing.name)).with_fix(t!(
            "registry.port.taken.fix",
            &project.name,
            free
        ));

        if free == 0 {
            return failure;
        }

        failure.with_remedy(Remedy::port_taken(free))
    }
}

pub fn same_dir(a: &str, b: &str) -> bool {
    clean(a) == clean(b)
}

fn holds(outer: &str, inner: &str) -> bool {
    clean(inner).starts_with(&format!("{}/", clean(outer)))
}

fn overlap(a: &str, b: &str) -> bool {
    same_dir(a, b) || holds(a, b) || holds(b, a)
}

pub(crate) fn valid_dir(dir: &str) -> bool {
    !dir.is_empty() && !dir.starts_with('/') && !dir.split('/').any(|segment| segment == "..")
}

pub(crate) fn bad(message: String, fix: String) -> protocol::Error {
    protocol::Error::new(ErrorCode::BadRequest, message).with_fix(fix)
}
