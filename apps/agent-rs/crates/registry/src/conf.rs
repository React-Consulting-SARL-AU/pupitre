use std::collections::{BTreeMap, BTreeSet, HashMap};

use gocompat::json::Value;

use crate::validate::valid_dir;
use crate::{NAME, Process, Project, ROOT_DIR, Route, decode, label_from, root_of, value, window};

/// The legacy one-process shape: a projects.conf line, or a local entry written before processes existed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub dir: String,
    pub repo: String,
    pub pkgmgr: String,
    pub host: String,
    pub port: i64,
    pub routes: Vec<Route>,
    pub cmd: String,
    pub install: String,
    pub branch: String,
}

impl Row {
    /// json.Unmarshal into a Row, refusing in encoding/json's words what it would refuse.
    pub fn decode(value: &Value) -> Result<Row, decode::Mismatch> {
        decode::row(value)
    }
}

/// The seventh column is a subdomain: it becomes the row's single route, under the machine's current domain.
pub fn parse_conf(raw: &[u8], domain: &str) -> Vec<Project> {
    let text = gocompat::utf8::lossy(raw);
    let mut rows = Vec::new();

    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let columns: Vec<&str> = line.split('|').collect();
        if columns.len() < 8 {
            continue;
        }

        let Ok(port) = columns[5].rsplit(':').next().unwrap_or_default().parse::<i64>() else {
            continue;
        };

        let mut row = Row {
            name: columns[0].to_string(),
            dir: columns[1].to_string(),
            repo: columns[2].to_string(),
            pkgmgr: columns[3].to_string(),
            host: columns[4].to_string(),
            port,
            cmd: columns[7].to_string(),
            ..Row::default()
        };

        let sub = value(columns[6]);
        if !sub.is_empty() {
            row.routes.push(Route { label: label_from(&row.name), port, hostname: compose(&sub, domain) });
        }

        if columns.len() > 8 {
            row.install = columns[8].to_string();
        }

        if columns.len() > 9 {
            row.branch = value(columns[9]);
        }

        rows.push(row);
    }

    group(&rows).0
}

/// Rows sharing the first segment of their dir share a repository; the map gives, by row name, the window each became.
pub fn group(rows: &[Row]) -> (Vec<Project>, BTreeMap<String, String>) {
    let mut order: Vec<String> = Vec::new();
    let mut by_root: HashMap<String, Vec<&Row>> = HashMap::new();
    let mut shared: HashMap<String, bool> = HashMap::new();

    for row in rows {
        let (root, _) = root_of(&row.dir);
        // A dir escaping the root groups with nothing, so load drops the row alone.
        let key = if root == ROOT_DIR || !valid_dir(&row.dir) { row.name.clone() } else { root.to_string() };

        if !by_root.contains_key(&key) {
            order.push(key.clone());
            shared.insert(key.clone(), key == root);
        }

        by_root.entry(key).or_default().push(row);
    }

    let mut windows = BTreeMap::new();
    let mut projects = Vec::new();

    for key in order {
        let group = &by_root[&key];
        let is_shared = shared[&key];

        let mut project = Project { dir: group[0].dir.clone(), name: group[0].name.clone(), protected: true, ..Project::default() };
        if is_shared {
            project.dir = key.clone();
            project.name = name_for(&key, group, rows);
        }

        let mut ids = BTreeSet::new();

        for row in group {
            if project.repo.is_empty() {
                project.repo = value(&row.repo);
            }

            if project.branch.is_empty() {
                project.branch = value(&row.branch);
            }

            let rest = if is_shared { root_of(&row.dir).1 } else { ROOT_DIR };

            let id = unique_id(&label_from(&row.name), &mut ids);
            windows.insert(row.name.clone(), window(&project.name, &id));

            project.processes.push(Process {
                id,
                dir: rest.to_string(),
                pkgmgr: row.pkgmgr.clone(),
                host: row.host.clone(),
                port: row.port,
                routes: row.routes.clone(),
                cmd: row.cmd.clone(),
                install: value(&row.install),
                protected: None,
                port_span: 1,
            });
        }

        projects.push(project);
    }

    (projects, windows)
}

fn name_for(root: &str, group: &[&Row], rows: &[Row]) -> String {
    if group.len() == 1 {
        return group[0].name.clone();
    }

    if NAME.is_match(root) && !held_outside(root, group, rows) {
        return root.to_string();
    }

    group.iter().find(|row| root_of(&row.dir).1 == ROOT_DIR).unwrap_or(&group[0]).name.clone()
}

fn held_outside(name: &str, group: &[&Row], rows: &[Row]) -> bool {
    let inside: BTreeSet<&str> = group.iter().map(|row| row.name.as_str()).collect();

    rows.iter().any(|row| row.name == name && !inside.contains(name))
}

fn unique_id(label: &str, ids: &mut BTreeSet<String>) -> String {
    let mut candidate = label.to_string();
    let mut rank = 2;

    while ids.contains(&candidate) {
        candidate = format!("{label}-{rank}");
        rank += 1;
    }

    ids.insert(candidate.clone());

    candidate
}

pub(crate) fn compose(sub: &str, domain: &str) -> String {
    if domain.is_empty() {
        return String::new();
    }

    format!("{sub}.{domain}")
}
