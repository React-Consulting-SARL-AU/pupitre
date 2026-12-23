use std::time::Duration;

use contract::{ErrorCode, FIELD_TEXT, Field, ServiceState};
use gocompat::json::is_zero;
use i18n::t;
use modules::{Context, Outcome, Result};
use registry::{File, Naming, Paths, Project};
use serde::Serialize;
use sys::{env, file, lock, systemd};

pub const STATE_RUNNING: &str = "running";
pub const STATE_STOPPED: &str = "stopped";
pub const STATE_FAILED: &str = "failed";
pub const STATE_ABSENT: &str = "absent";

pub const MODE_PATH: &str = "/etc/pupitre/exposure";

/// Registry holders release it within milliseconds.
const REGISTRY_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Route {
    pub hostname: String,
    pub service: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub project: String,
    pub protected: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    pub provider: Option<String>,
    pub installed: bool,
    pub state: String,
    pub routes: Vec<Route>,
}

/// The gate for every name: it answers a protected one itself, and forwards to the service.
pub fn gate(published: &[Route]) -> Vec<gate::Route> {
    published
        .iter()
        .map(|route| gate::Route {
            hostname: route.hostname.clone(),
            upstream: route.service.strip_prefix("http://").unwrap_or(&route.service).to_string(),
            project: route.project.clone(),
            protected: route.protected,
        })
        .collect()
}

pub fn declared(ctx: &dyn sys::Context) -> Vec<Project> {
    File::load(ctx, &Paths::default()).projects
}

/// Rewrites the registry under the sessions' projects lock, so a project added meanwhile is not lost.
pub fn move_domain(ctx: &Context, to: &str) -> Result<Vec<String>> {
    let _held = match lock::hold(ctx.projects_lock(), REGISTRY_WAIT) {
        Ok(held) => held,
        Err(error) if lock::is_held(&error) => {
            return Err(protocol::Error::new(ErrorCode::Busy, t!("state.registry.busy")).with_fix(t!("state.registry.busy.fix")).into());
        }
        Err(error) => return Err(error.into()),
    };

    let from = env::get(ctx, env::DOMAIN_KEY)?.unwrap_or_default();
    let paths = Paths { lock: ctx.projects_lock().to_string(), ..Paths::default() };

    File::load(ctx, &paths).rehost(ctx, &from, to).map_err(|error| match error {
        registry::Error::Refused(refusal) => refusal.into(),
        registry::Error::Sys(error) => error.into(),
    })
}

/// The two optional fields every provider that publishes names asks for.
pub fn naming_fields() -> [Field; 2] {
    ["name_prefix", "name_suffix"].map(|key| Field {
        key: key.into(),
        kind: FIELD_TEXT.into(),
        label: t!(&format!("module.exposure.{key}.label")),
        help: t!(&format!("module.exposure.{key}.help")),
        pattern: contract::PROJECT_RULES.affix_pattern.clone(),
        max_length: contract::PROJECT_RULES.affix_max as i64,
        ..Field::default()
    })
}

/// Left for the registry, which puts them around the names declared from now on; no name already there moves.
pub fn store_naming(ctx: &Context) -> sys::Result<bool> {
    let naming = Naming::new(&ctx.string("name_prefix"), &ctx.string("name_suffix"));
    let mut stored = false;

    for (key, value) in [(env::NAME_PREFIX_KEY, naming.prefix), (env::NAME_SUFFIX_KEY, naming.suffix)] {
        stored = if value.is_empty() { env::unset(ctx, key)? } else { env::set(ctx, key, &value)? } || stored;
    }

    Ok(stored)
}

/// Its domain, and what it put around the names.
pub fn forget_names(ctx: &Context) -> sys::Result<bool> {
    let mut forgotten = false;

    for key in [env::DOMAIN_KEY, env::NAME_PREFIX_KEY, env::NAME_SUFFIX_KEY] {
        forgotten = env::unset(ctx, key)? || forgotten;
    }

    Ok(forgotten)
}

/// Must run before the new domain is stored: move_domain reads the old one from the environment file.
pub fn move_routes(ctx: &Context) -> Result<()> {
    ctx.step("move-routes", || {
        let moved = move_domain(ctx, &ctx.string("domain"))?;
        if moved.is_empty() {
            return Ok(Outcome::Skipped);
        }

        ctx.log(&format!("{} name(s) moved under {}", moved.len(), ctx.string("domain")));

        Ok(Outcome::Done)
    })
}

pub fn marker(provider: &str) -> Vec<u8> {
    format!("{provider}\n").into_bytes()
}

pub fn held_by_another(ctx: &dyn sys::Context, provider: &str) -> bool {
    let Ok(raw) = file::read(ctx, MODE_PATH) else {
        return false;
    };

    let held = String::from_utf8_lossy(&raw);
    let held = held.trim();

    !held.is_empty() && held != provider
}

/// same_at also compares the mode, so a marker an older agent left readable is closed.
pub fn declare_mode(ctx: &Context, provider: &str) -> Result<()> {
    ctx.step("declare-mode", || {
        if file::same_at(ctx, MODE_PATH, &marker(provider), 0o600) {
            return Ok(Outcome::Skipped);
        }

        ctx.sys().mkdir_all(parent(MODE_PATH), 0o700)?;
        file::write_atomic(ctx, MODE_PATH, &marker(provider), 0o600)?;

        Ok(Outcome::Done)
    })
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or(".", |(dir, _)| if dir.is_empty() { "/" } else { dir })
}

/// Falls back to /etc/pupitre/env: a command runs long after the install, without its configuration.
pub fn domain_of(ctx: &Context) -> String {
    let domain = ctx.string("domain");
    if !domain.is_empty() {
        return domain;
    }

    env::get(ctx, env::DOMAIN_KEY).ok().flatten().unwrap_or_default()
}

/// What a provider serves: every project route under the domain.
pub fn published(ctx: &dyn sys::Context, domain: &str) -> Vec<Route> {
    routes_for(domain, &declared(ctx))
}

pub fn routes_for(domain: &str, projects: &[Project]) -> Vec<Route> {
    if domain.is_empty() {
        return Vec::new();
    }

    let suffix = format!(".{domain}");
    let mut list = Vec::new();

    for project in projects {
        for process in &project.processes {
            for route in &process.routes {
                if route.hostname.is_empty() || !route.hostname.ends_with(&suffix) {
                    continue;
                }

                list.push(Route {
                    hostname: route.hostname.clone(),
                    service: format!("http://{}:{}", process.host, route.port),
                    project: project.name.clone(),
                    protected: project.guards(process),
                });
            }
        }
    }

    list
}

pub fn state(ctx: &dyn sys::Context, present: bool, unit: &str) -> String {
    if !present {
        return STATE_ABSENT.into();
    }

    match systemd::state(ctx, unit) {
        ServiceState::Running => STATE_RUNNING,
        ServiceState::Failed => STATE_FAILED,
        ServiceState::Stopped => STATE_STOPPED,
        _ => STATE_ABSENT,
    }
    .into()
}

#[cfg(test)]
mod tests;
