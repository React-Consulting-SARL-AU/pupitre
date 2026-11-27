use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use gocompat::json::{Map, Value, as_any, to_value};
use gocompat::sprintf;
use registry::{Row, group, label_from};
use sys::env::{DEBUG_PORTS_KEY, DOMAIN_KEY};

use crate::context::{Context, Refusal};
use crate::key_signers::key_signers;
use crate::{Migration, Target};

/// Ids are fixed for good: the machine remembers numbers, so a moved one runs twice or never.
pub fn all() -> Vec<Migration> {
    vec![
        migration(1, "projects-local-json", "0.1.0", &[Target::PROJECTS_CONF, Target::PROJECTS], projects_local_to_json),
        migration(2, "projects-processes", "0.2.0", &[Target::PROJECTS, Target::ENV], projects_to_processes),
        migration(3, "projects-boot", "0.3.0", &[Target::PROJECTS], projects_boot),
        migration(4, "runtime-versions", "0.3.0", &[Target::INSTALL], runtime_versions),
        migration(5, "projects-runtimes", "0.3.0", &[Target::PROJECTS], projects_runtimes),
        migration(6, "key-signers", "0.10.0", &[Target::SIGNERS], key_signers),
        migration(7, "projects-protected", "1.2.0", &[Target::PROJECTS], projects_protected),
        migration(8, "license-cache", "2.0.0", &[Target::ENTITLEMENT, Target::LICENSE], license_cache),
        migration(9, "browser-without-gallery", "2.1.0", &[Target::INSTALL], browser_without_gallery),
        migration(10, "processes-port-span", "2.2.0", &[Target::PROJECTS], processes_port_span),
    ]
}

fn migration(id: i64, slug: &str, since: &str, touches: &[Target], apply: fn(&Context) -> Result<(), Refusal>) -> Migration {
    Migration { id, slug: slug.to_string(), since: since.to_string(), touches: touches.to_vec(), apply: Arc::new(apply) }
}

/// Gives every object of the array the key it lacks, as `if _, answered := fields[key]; !answered` did.
fn fill(entries: Option<&mut Value>, key: &str, value: &Value) -> bool {
    let Some(Value::Array(entries)) = entries else {
        return false;
    };

    let mut changed = false;

    for entry in entries {
        if let Value::Object(fields) = entry
            && !fields.contains_key(key)
        {
            fields.insert(key.to_string(), value.clone());
            changed = true;
        }
    }

    changed
}

fn every_project(ctx: &Context, key: &str, value: Value) -> Result<(), Refusal> {
    let Some(mut document) = ctx.json(&Target::PROJECTS)? else {
        return Ok(());
    };

    if !fill(document.get_mut("projects"), key, &value) {
        return Ok(());
    }

    ctx.set_json(&Target::PROJECTS, &document)
}

/// A process held one port; it now names how many it holds from that one on.
fn processes_port_span(ctx: &Context) -> Result<(), Refusal> {
    let Some(mut document) = ctx.json(&Target::PROJECTS)? else {
        return Ok(());
    };

    let mut changed = false;

    if let Some(Value::Array(entries)) = document.get_mut("projects") {
        for entry in entries {
            changed |= fill(entry.get_mut("processes"), "port_span", &Value::from(1));
        }
    }

    if !changed {
        return Ok(());
    }

    ctx.set_json(&Target::PROJECTS, &document)
}

/// The screenshot gallery is gone, and with it the name it was published under.
fn browser_without_gallery(ctx: &Context) -> Result<(), Refusal> {
    let Some(mut document) = ctx.json(&Target::INSTALL)? else {
        return Ok(());
    };

    let held = match document.get_mut("config").and_then(|config| config.get_mut("ai.browser")) {
        Some(Value::Object(values)) => values.remove("subdomain").is_some(),
        _ => false,
    };

    if !held {
        return Ok(());
    }

    ctx.set_json(&Target::INSTALL, &document)
}

/// Carried over rather than awaited from the platform: an offline server keeps its seven days of tolerance.
fn license_cache(ctx: &Context) -> Result<(), Refusal> {
    let Some(cached) = ctx.read(&Target::ENTITLEMENT)? else {
        return Ok(());
    };

    if !ctx.exists(&Target::LICENSE) {
        ctx.write(&Target::LICENSE, &cached)?;
    }

    Ok(ctx.remove(&Target::ENTITLEMENT)?)
}

/// Every project published before the access gate goes behind it: its names answered anyone holding the URL.
fn projects_protected(ctx: &Context) -> Result<(), Refusal> {
    every_project(ctx, "protected", Value::Bool(true))
}

/// Frozen with this migration: the runtimes mise held at a single version when it was written.
const VERSIONED_RUNTIMES: [&str; 7] = ["node", "java", "python", "go", "php", "ruby", "rust"];

fn runtime_versions(ctx: &Context) -> Result<(), Refusal> {
    let Some(mut document) = ctx.json(&Target::INSTALL)? else {
        return Ok(());
    };

    let mut changed = false;

    if let Some(Value::Object(config)) = document.get_mut("config") {
        for tool in VERSIONED_RUNTIMES {
            let Some(Value::Object(values)) = config.get_mut(&format!("runtime.{tool}")) else {
                continue;
            };

            let Some(version) = values.remove(&format!("{tool}_version")) else {
                continue;
            };

            let several = format!("{tool}_versions");
            if !values.contains_key(&several) && !version.is_null() && version != Value::String(String::new()) {
                values.insert(several, Value::Array(vec![version]));
            }

            changed = true;
        }
    }

    if !changed {
        return Ok(());
    }

    ctx.set_json(&Target::INSTALL, &document)
}

fn projects_runtimes(ctx: &Context) -> Result<(), Refusal> {
    every_project(ctx, "runtimes", Value::Object(Map::new()))
}

fn projects_boot(ctx: &Context) -> Result<(), Refusal> {
    every_project(ctx, "boot", Value::Bool(false))
}

/// Rows sharing a first folder segment shared one repository in the old format ("-" after the first row).
fn projects_to_processes(ctx: &Context) -> Result<(), Refusal> {
    let Some(mut document) = ctx.json(&Target::PROJECTS)? else {
        return Ok(());
    };

    let entries = match document.get("projects") {
        Some(Value::Array(entries)) => entries.clone(),
        _ => Vec::new(),
    };

    let mut kept = Vec::new();
    let mut rows = Vec::new();

    for entry in entries {
        if entry.get("processes").is_some_and(|processes| !processes.is_null()) {
            kept.push(entry);
            continue;
        }

        rows.push(Row::decode(&entry)?);
    }

    if rows.is_empty() {
        return Ok(());
    }

    let (projects, windows) = group(&rows);

    for project in &projects {
        if project.processes.len() > 1 {
            ctx.log(&sprintf!("projects: %d rows under %s become the project %s", project.processes.len(), &project.dir, &project.name));
        }

        kept.push(as_any(to_value(project)));
    }

    document.insert("projects".to_string(), Value::Array(kept));
    ctx.set_json(&Target::PROJECTS, &document)?;

    rename_debug_ports(ctx, &windows)
}

/// PUPITRE_DEBUG_PORTS named projects; it names windows now, <project>/<process>.
fn rename_debug_ports(ctx: &Context, windows: &BTreeMap<String, String>) -> Result<(), Refusal> {
    let Some(mut lines) = ctx.lines(&Target::ENV)? else {
        return Ok(());
    };

    let prefix = format!("{DEBUG_PORTS_KEY}=");
    let mut changed = false;

    for line in &mut lines {
        let Some(value) = line.strip_prefix(&prefix) else {
            continue;
        };

        let quote = if value.starts_with(['"', '\'']) { &value[..1] } else { "" };
        let mut entries = Vec::new();

        for entry in value.trim_matches(['"', '\'']).split_whitespace() {
            match entry.split_once(':') {
                Some((name, port)) if windows.contains_key(name) => {
                    entries.push(format!("{}:{port}", windows[name]));
                    changed = true;
                }
                _ => entries.push(entry.to_string()),
            }
        }

        *line = format!("{prefix}{quote}{}{quote}", entries.join(" "));
    }

    if !changed {
        return Ok(());
    }

    ctx.set_lines(&Target::ENV, &lines)
}

/// Column order of the pipe-separated projects.conf the agent wrote before its JSON registry.
const CONF_NAME: usize = 0;
const CONF_DIR: usize = 1;
const CONF_REPO: usize = 2;
const CONF_PKGMGR: usize = 3;
const CONF_HOST: usize = 4;
const CONF_PORT: usize = 5;
const CONF_SUB: usize = 6;
const CONF_CMD: usize = 7;
const CONF_INSTALL: usize = 8;
const CONF_BRANCH: usize = 9;
const CONF_COLUMNS: usize = 8;

/// Without a domain a route keeps only its port; the dropped subdomain is logged so a reader can give it back.
fn projects_local_to_json(ctx: &Context) -> Result<(), Refusal> {
    let Some(lines) = ctx.lines(&Target::PROJECTS_CONF)? else {
        return Ok(());
    };

    let domain = domain_of(ctx);
    let mut projects = existing_projects(ctx);
    let mut declared = BTreeSet::new();

    for project in &projects {
        // Go's type assertion panicked here, and the engine reported that panic as the refusal.
        let Value::Object(fields) = project else {
            return Err(sprintf!(
                "migration 1 panicked: interface conversion: interface {} is %s, not map[string]interface {}",
                go_type(project)
            )
            .into());
        };

        declared.insert(fields.get("name").and_then(Value::as_str).unwrap_or_default().to_string());
    }

    for line in &lines {
        let Some(row) = parse_conf_row(line) else {
            continue;
        };

        let name = row.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
        if declared.contains(&name) {
            continue;
        }

        let sub = row.get("subdomain").and_then(Value::as_str).unwrap_or_default();
        if !sub.is_empty() && domain.is_empty() {
            ctx.log(&sprintf!("projects: %s kept its subdomain %q without a hostname: the machine has no %s", &name, sub, DOMAIN_KEY));
        }

        projects.push(Value::Object(routed(row, &domain)));
        declared.insert(name);
    }

    ctx.set_json(&Target::PROJECTS, &Map::from_iter([("projects".to_string(), Value::Array(projects))]))?;

    Ok(ctx.remove(&Target::PROJECTS_CONF)?)
}

/// What %T names in a Go panic for a value json.Unmarshal put in an `any`.
fn go_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "nil",
        Value::Bool(_) => "bool",
        Value::Number(_) => "float64",
        Value::String(_) => "string",
        Value::Array(_) => "[]interface {}",
        Value::Object(_) => "map[string]interface {}",
    }
}

/// A run cut between the write and the removal leaves both files: the JSON wins, old rows only fill its gaps.
fn existing_projects(ctx: &Context) -> Vec<Value> {
    match ctx.json(&Target::PROJECTS) {
        Ok(Some(mut document)) => match document.remove("projects") {
            Some(Value::Array(projects)) => projects,
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn parse_conf_row(line: &str) -> Option<Map<String, Value>> {
    let line = line.trim_end_matches('\r');
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }

    let columns: Vec<&str> = line.split('|').collect();
    if columns.len() < CONF_COLUMNS {
        return None;
    }

    let port_column = columns[CONF_PORT];
    let port: i64 = port_column[port_column.rfind(':').map_or(0, |colon| colon + 1)..].parse().ok()?;

    let mut row = Map::from_iter([
        ("name".to_string(), Value::from(columns[CONF_NAME])),
        ("dir".to_string(), Value::from(columns[CONF_DIR])),
        ("repo".to_string(), Value::from(dashless(columns[CONF_REPO]))),
        ("pkgmgr".to_string(), Value::from(columns[CONF_PKGMGR])),
        ("host".to_string(), Value::from(columns[CONF_HOST])),
        ("port".to_string(), Value::from(port)),
        ("subdomain".to_string(), Value::from(dashless(columns[CONF_SUB]))),
        ("cmd".to_string(), Value::from(columns[CONF_CMD])),
    ]);

    if columns.len() > CONF_INSTALL {
        row.insert("install".to_string(), Value::from(dashless(columns[CONF_INSTALL])));
    }

    if columns.len() > CONF_BRANCH {
        row.insert("branch".to_string(), Value::from(dashless(columns[CONF_BRANCH])));
    }

    Some(row)
}

fn routed(mut row: Map<String, Value>, domain: &str) -> Map<String, Value> {
    let sub = match row.remove("subdomain") {
        Some(Value::String(sub)) => sub,
        _ => String::new(),
    };

    let mut routes = Vec::new();

    if !sub.is_empty() {
        let name = row.get("name").and_then(Value::as_str).unwrap_or_default();
        let mut route = Map::from_iter([
            ("label".to_string(), Value::from(label_from(name))),
            ("port".to_string(), row.get("port").cloned().unwrap_or(Value::Null)),
        ]);

        if !domain.is_empty() {
            route.insert("hostname".to_string(), Value::from(format!("{sub}.{domain}")));
        }

        routes.push(Value::Object(route));
    }

    row.insert("routes".to_string(), Value::Array(routes));

    for key in ["repo", "install", "branch"] {
        if row.get(key).and_then(Value::as_str).unwrap_or_default().is_empty() {
            row.remove(key);
        }
    }

    row
}

fn domain_of(ctx: &Context) -> String {
    let Ok(Some(lines)) = ctx.lines(&Target::ENV) else {
        return String::new();
    };

    let prefix = format!("{DOMAIN_KEY}=");

    lines.iter().find_map(|line| line.strip_prefix(&prefix)).map(|value| value.trim().to_string()).unwrap_or_default()
}

fn dashless(field: &str) -> String {
    if field == "-" {
        return String::new();
    }

    field.trim().to_string()
}
