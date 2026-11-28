use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{File, Process, Project, Route};

/// Relative to the projects user's home; `pupitred env` reads it as that user, who cannot read the registry.
pub const ENVIRONMENT_FILE: &str = ".pupitre/environment.json";

/// The names are a contract with the clients' own scripts: one is added, never renamed nor removed.
pub type Environment = BTreeMap<String, String>;

/// Sorted as whole pairs, as Go sorts them: X2=… comes before X=….
pub fn list(env: &Environment) -> Vec<String> {
    let mut pairs: Vec<String> = env.iter().map(|(name, value)| format!("{name}={value}")).collect();
    pairs.sort();

    pairs
}

pub fn machine_environment(projects: &str, domain: &str) -> Environment {
    let mut env = Environment::from([("PUPITRE".to_string(), "1".to_string()), ("PUPITRE_PROJECTS_DIR".to_string(), projects.to_string())]);

    if !domain.is_empty() {
        env.insert("PUPITRE_DOMAIN".to_string(), domain.to_string());
    }

    env
}

impl Project {
    pub fn environment(&self, projects: &str, domain: &str) -> Environment {
        let mut env = machine_environment(projects, domain);

        env.insert("PUPITRE_PROJECT".to_string(), self.name.clone());
        env.insert("PUPITRE_PROJECT_DIR".to_string(), self.path(projects));

        let url = self.url();
        if !url.is_empty() {
            env.insert("PUPITRE_PROJECT_URL".to_string(), url);
        }

        for process in &self.processes {
            let prefix = format!("PUPITRE_PROCESS_{}", env_name(&process.id));
            env.insert(format!("{prefix}_PORT"), process.port.to_string());
            env.insert(format!("{prefix}_PORT_RANGE"), process.port_range());
            env.insert(format!("{prefix}_URL"), process.url());
        }

        env
    }

    pub fn process_environment(&self, projects: &str, domain: &str, process: &Process) -> Environment {
        let mut env = self.environment(projects, domain);

        env.insert("PUPITRE_PROCESS".to_string(), process.id.clone());
        env.insert("PUPITRE_PROCESS_DIR".to_string(), process.path(&self.path(projects)));
        env.insert("PUPITRE_HOST".to_string(), process.host.clone());
        env.insert("PUPITRE_PORT".to_string(), process.port.to_string());
        env.insert("PUPITRE_PORT_LAST".to_string(), process.span_end().to_string());
        env.insert("PUPITRE_PORT_RANGE".to_string(), process.port_range());
        env.insert("PUPITRE_URL".to_string(), process.url());
        env.insert("PUPITRE_LOCAL_URL".to_string(), process.local_url());

        if let Some(route) = process.primary() {
            env.insert("PUPITRE_PUBLIC_URL".to_string(), format!("https://{}", route.hostname));
        }

        for route in &process.routes {
            let prefix = format!("PUPITRE_ROUTE_{}", env_name(&route.label));
            env.insert(format!("{prefix}_PORT"), route.port.to_string());
            env.insert(format!("{prefix}_URL"), route_url(process, route));
        }

        env
    }
}

fn route_url(process: &Process, route: &Route) -> String {
    if !route.hostname.is_empty() {
        return format!("https://{}", route.hostname);
    }

    format!("http://{}:{}", process.host, route.port)
}

/// Both are DNS labels, so the mapping is one to one.
fn env_name(id: &str) -> String {
    id.replace('-', "_").to_uppercase()
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentPlace {
    pub path: String,
    pub env: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentDocument {
    pub machine: Option<Vec<String>>,
    pub places: Option<Vec<EnvironmentPlace>>,
}

impl File {
    /// A process at the project's root gives the root its own environment; two processes on one folder leave it to the first.
    pub fn environment_document(&self) -> EnvironmentDocument {
        let projects = self.paths.resolved().projects;
        let mut places = Vec::new();
        let mut seen = BTreeSet::new();

        let mut place = |path: String, env: Environment| {
            if seen.insert(path.clone()) {
                places.push(EnvironmentPlace { path, env: Some(list(&env)) });
            }
        };

        for project in &self.projects {
            let root = project.path(&projects);

            for process in &project.processes {
                place(process.path(&root), project.process_environment(&projects, &self.domain, process));
            }

            place(root, project.environment(&projects, &self.domain));
        }

        EnvironmentDocument { machine: Some(list(&machine_environment(&projects, &self.domain))), places: Some(places) }
    }
}

impl EnvironmentDocument {
    /// The deepest declared folder holding dir decides; outside every project, the machine's.
    pub fn at(&self, dir: &str) -> Vec<String> {
        let mut chosen = self.machine.clone().unwrap_or_default();
        let mut depth = None;

        for place in self.places.iter().flatten() {
            if dir != place.path && !dir.starts_with(&format!("{}/", place.path.trim_end_matches('/'))) {
                continue;
            }

            if depth.is_none_or(|deepest| place.path.len() > deepest) {
                chosen = place.env.clone().unwrap_or_default();
                depth = Some(place.path.len());
            }
        }

        chosen
    }
}
