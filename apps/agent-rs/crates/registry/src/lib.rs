use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::LazyLock;

use gocompat::json::is_zero;
use regex::Regex;
use serde::Serialize;

mod conf;
mod decode;
mod environment;
mod file;
mod naming;
mod scan;
mod validate;

pub use conf::{Row, group, parse_conf};
pub use decode::Mismatch;
pub use environment::{ENVIRONMENT_FILE, Environment, EnvironmentDocument, EnvironmentPlace, list, machine_environment};
pub use file::{File, Patch, not_found, parse_local};
pub use naming::Naming;
pub use scan::syntax_error;
pub use validate::{RouteRequest, resolve_routes, same_dir};

pub const DEFAULT_CONF: &str = "/etc/pupitre/projects.conf";
pub const DEFAULT_LOCAL: &str = "/etc/pupitre/projects.local.json";
pub const PROJECTS_DIR: &str = "/home/dev/projects";

/// Machine state rather than configuration, hence /var/lib and not /etc.
pub const DEFAULT_RUNNING: &str = "/var/lib/pupitre/projects.running.json";

pub const DEFAULT_LOCK: &str = "/var/lib/pupitre/projects.lock";

pub const FIRST_PORT: i64 = 3000;
pub const LAST_PORT: i64 = 65535;

pub const SUBDOMAIN_MAX: usize = 190;
pub const HOSTNAME_MAX: usize = 253;
pub const LABEL_MAX: usize = 63;

pub const LOOPBACK: &str = "127.0.0.1";

pub const ROOT_DIR: &str = ".";

const SUB_LABEL: &str = "[a-z0-9](?:[a-z0-9-]*[a-z0-9])?";

pub fn port_span_max() -> i64 {
    contract::PROJECT_RULES.port_span_max
}

static NAME: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must("^[a-z0-9][a-z0-9._-]*$"));
static DIR: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(&contract::PROJECT_RULES.dir_pattern));
static SUBDOMAIN: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(&format!(r"^{SUB_LABEL}(?:\.{SUB_LABEL})*$")));
static LABEL: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(&format!("^{SUB_LABEL}$")));
static HOSTNAME: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(&format!(r"^{SUB_LABEL}(?:\.{SUB_LABEL})+$")));
static NOT_LABEL: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must("[^a-z0-9-]+"));
static DASHES: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must("-{2,}"));

pub static BRANCH: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must("^[A-Za-z0-9][A-Za-z0-9._/-]{0,199}$"));
pub static LOCALHOST: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(&format!(r"^(?:{SUB_LABEL}\.)+localhost$")));

pub fn label_from(name: &str) -> String {
    let lower: String = name.chars().map(go_lower).collect();
    let label = DASHES.replace_all(&NOT_LABEL.replace_all(&lower, "-"), "-").trim_matches('-').to_string();
    if label.is_empty() {
        return "web".to_string();
    }

    label
}

/// strings.ToLower maps rune by rune, where Rust's full mapping turns İ into two characters.
fn go_lower(character: char) -> char {
    character.to_lowercase().next().unwrap_or(character)
}

/// Hostname is stored resolved: nothing ever recomposes it from a subdomain and the current domain.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Route {
    pub label: String,
    pub port: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub hostname: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Process {
    pub id: String,
    pub dir: String,
    pub pkgmgr: String,
    pub host: String,
    pub port: i64,
    pub routes: Vec<Route>,
    pub cmd: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub install: String,
    /// None follows the project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protected: Option<bool>,
    /// The ports from Port on that the process hands out itself: nothing else may declare them.
    pub port_span: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Project {
    pub name: String,
    pub dir: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub repo: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub branch: String,
    pub processes: Vec<Process>,
    pub boot: bool,
    /// By mise tool; an absent tool runs at the machine's default version. None is written as null, as Go writes a nil map.
    pub runtimes: Option<BTreeMap<String, String>>,
    pub protected: bool,
    /// None follows the exposure module's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub naming: Option<Naming>,
    #[serde(skip)]
    pub local: bool,
}

impl Process {
    pub fn is_service(&self) -> bool {
        self.pkgmgr == "service"
    }

    pub fn primary(&self) -> Option<&Route> {
        self.routes.iter().find(|route| route.port == self.port && !route.hostname.is_empty())
    }

    /// Without a published main route, "https://…" would be an address that does not answer.
    pub fn url(&self) -> String {
        match self.primary() {
            Some(route) => format!("https://{}", route.hostname),
            None => self.local_url(),
        }
    }

    pub fn local_url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }

    pub fn hostnames(&self) -> Vec<String> {
        self.routes.iter().filter(|route| !route.hostname.is_empty()).map(|route| route.hostname.clone()).collect()
    }

    pub fn span_end(&self) -> i64 {
        self.port + self.port_span.max(1) - 1
    }

    pub fn spans(&self, port: i64) -> bool {
        port >= self.port && port <= self.span_end()
    }

    /// Its whole span, then the routes that point outside it.
    pub fn ports(&self) -> Vec<i64> {
        let mut ports: Vec<i64> = (self.port..=self.span_end()).collect();

        for route in &self.routes {
            if !self.spans(route.port) && !ports.contains(&route.port) {
                ports.push(route.port);
            }
        }

        ports
    }

    pub fn port_range(&self) -> String {
        format!("{}-{}", self.port, self.span_end())
    }

    pub fn install_command(&self) -> String {
        let explicit = value(&self.install);
        if !explicit.is_empty() {
            return explicit;
        }

        install_command_of(&self.pkgmgr).to_string()
    }

    pub fn path(&self, project_path: &str) -> String {
        if self.dir.is_empty() || self.dir == ROOT_DIR {
            return project_path.to_string();
        }

        under(project_path, &self.dir)
    }

    pub fn contract(&self, project_path: &str) -> contract::ProjectProcess {
        let routes = self
            .routes
            .iter()
            .map(|route| contract::Route { label: route.label.clone(), port: route.port, hostname: route.hostname.clone() })
            .collect();

        contract::ProjectProcess {
            id: self.id.clone(),
            dir: self.dir.clone(),
            path: self.path(project_path),
            pkgmgr: self.pkgmgr.clone(),
            host: self.host.clone(),
            port: self.port,
            routes: Some(routes),
            cmd: self.cmd.clone(),
            install: self.install_command(),
            protected: self.protected,
            port_span: self.port_span,
            ..contract::ProjectProcess::default()
        }
    }
}

pub fn install_command_of(pkgmgr: &str) -> &'static str {
    match pkgmgr {
        "bun" => "bun install",
        "pnpm" => "pnpm install",
        "npm" => "npm install",
        "uv" => "uv sync",
        "gradle" => "./gradlew --version",
        _ => "",
    }
}

/// Unambiguous because neither a project name nor a process id admits a slash.
pub fn window(project: &str, process: &str) -> String {
    format!("{project}/{process}")
}

pub fn split_window(window: &str) -> Option<(&str, &str)> {
    window.split_once('/').filter(|(project, process)| !project.is_empty() && !process.is_empty())
}

impl Project {
    /// Whether the names of this process answer only to an access key.
    pub fn guards(&self, process: &Process) -> bool {
        process.protected.unwrap_or(self.protected)
    }

    /// What its names carry: its own affixes, each empty one following the server's.
    pub fn affixes(&self, server: &Naming) -> Naming {
        self.naming.as_ref().map_or_else(|| server.clone(), |own| own.or(server))
    }

    pub fn window(&self, process: &str) -> String {
        window(&self.name, process)
    }

    pub fn is_service(&self) -> bool {
        !self.processes.is_empty() && self.processes.iter().all(Process::is_service)
    }

    pub fn process(&self, id: &str) -> Option<&Process> {
        self.processes.iter().find(|process| process.id == id)
    }

    pub fn path(&self, projects: &str) -> String {
        under(projects, &self.dir)
    }

    pub fn root_path(&self, projects: &str) -> String {
        self.path(projects)
    }

    pub fn primary(&self) -> Option<(&Process, &Route)> {
        self.processes.iter().find_map(|process| process.primary().map(|route| (process, route)))
    }

    pub fn url(&self) -> String {
        if let Some((process, _)) = self.primary() {
            return process.url();
        }

        self.processes.first().map(Process::url).unwrap_or_default()
    }

    pub fn hostnames(&self) -> Vec<String> {
        self.processes.iter().flat_map(Process::hostnames).collect()
    }

    pub fn ports(&self) -> Vec<i64> {
        self.processes.iter().flat_map(Process::ports).collect()
    }

    pub fn hosts(&self) -> Vec<String> {
        self.processes.iter().map(|process| process.host.clone()).collect()
    }

    pub fn contract(&self, projects: &str) -> contract::Project {
        let path = self.path(projects);

        contract::Project {
            name: self.name.clone(),
            dir: self.dir.clone(),
            path: path.clone(),
            repo: value(&self.repo),
            branch: value(&self.branch),
            processes: Some(self.processes.iter().map(|process| process.contract(&path)).collect()),
            boot: self.boot,
            runtimes: Some(self.runtimes.clone().unwrap_or_default()),
            protected: self.protected,
            naming: self
                .naming
                .as_ref()
                .map(|naming| contract::ProjectNaming { prefix: naming.prefix.clone(), suffix: naming.suffix.clone() }),
            ..contract::Project::default()
        }
    }
}

fn root_of(dir: &str) -> (&str, &str) {
    let (root, rest) = dir.split_once('/').unwrap_or((dir, ""));
    if root.is_empty() || root == ROOT_DIR {
        return (ROOT_DIR, ROOT_DIR);
    }

    (root, if rest.is_empty() { ROOT_DIR } else { rest })
}

/// Returns "" for a path escaping root: the registry file is hand-edited.
pub fn under(root: &str, relative: &str) -> String {
    let base = clean(root);
    let full = clean(&format!("{base}/{relative}"));

    if full != base && !full.starts_with(&format!("{base}/")) {
        return String::new();
    }

    full
}

/// path.Clean: one slash between names, no "." and no ".." a name before it cancels.
fn clean(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }

    let rooted = path.starts_with('/');
    let mut names: Vec<&str> = Vec::new();

    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." if names.last().is_some_and(|last| *last != "..") => {
                names.pop();
            }
            ".." if rooted => {}
            name => names.push(name),
        }
    }

    match (rooted, names.join("/")) {
        (true, joined) => format!("/{joined}"),
        (false, joined) if joined.is_empty() => ".".to_string(),
        (false, joined) => joined,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paths {
    pub conf: String,
    pub local: String,
    pub projects: String,
    pub running: String,
    pub backups: String,
    /// Empty means no lock, which the tests rely on.
    pub lock: String,
}

impl Paths {
    pub fn resolved(&self) -> Paths {
        let or = |value: &str, default: &str| if value.is_empty() { default.to_string() } else { value.to_string() };

        Paths {
            conf: or(&self.conf, DEFAULT_CONF),
            local: or(&self.local, DEFAULT_LOCAL),
            projects: or(&self.projects, PROJECTS_DIR),
            running: or(&self.running, DEFAULT_RUNNING),
            ..self.clone()
        }
    }
}

/// The ports a set of projects declares, as one set.
pub type Ports = BTreeSet<i64>;

fn value(field: &str) -> String {
    if field == "-" {
        return String::new();
    }

    field.trim().to_string()
}

/// What a write on the registry refuses with: the protocol's own refusal, or the machine's failure under it.
#[derive(Debug)]
pub enum Error {
    Refused(protocol::Error),
    Sys(sys::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Refused(refusal) => refusal.fmt(f),
            Error::Sys(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<sys::Error> for Error {
    fn from(error: sys::Error) -> Error {
        Error::Sys(error)
    }
}

impl From<protocol::Error> for Error {
    fn from(refusal: protocol::Error) -> Error {
        Error::Refused(refusal)
    }
}

#[cfg(test)]
mod tests;
