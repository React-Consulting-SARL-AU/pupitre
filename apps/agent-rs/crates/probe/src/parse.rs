use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

use crate::{Decimal, Port};

static SS_PROCESS: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r#"\(\("([^"]+)""#));

pub fn os_release(raw: &[u8]) -> (String, String) {
    let mut id = String::new();
    let mut version = String::new();

    for line in gocompat::utf8::lossy(raw).split('\n') {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };

        match key {
            "ID" if id.is_empty() => id = unquote(value),
            "VERSION_ID" if version.is_empty() => version = unquote(value),
            _ => {}
        }
    }

    (id, version)
}

fn unquote(value: &str) -> String {
    let value = value.trim();

    for quote in ['"', '\''] {
        if value.len() >= 2 && value.starts_with(quote) && value.ends_with(quote) {
            return value[1..value.len() - 1].to_string();
        }
    }

    value.to_string()
}

pub fn normalize_arch(machine: &str) -> &str {
    match machine {
        "x86_64" | "amd64" => "amd64",
        "aarch64" | "arm64" => "arm64",
        other => other,
    }
}

pub fn free_bytes(out: &str) -> i64 {
    out.split('\n').find(|line| line.starts_with("Mem:")).map_or(0, second_field)
}

pub fn mem_info_bytes(raw: &[u8]) -> i64 {
    let text = gocompat::utf8::lossy(raw);

    text.split('\n').find(|line| line.starts_with("MemTotal:")).map_or(0, |line| second_field(line) * 1024)
}

fn second_field(line: &str) -> i64 {
    line.split_whitespace().nth(1).and_then(|field| field.parse().ok()).unwrap_or(0)
}

pub fn avail_bytes(out: &str) -> i64 {
    let lines: Vec<&str> = out.trim_end_matches('\n').split('\n').collect();
    if lines.len() < 2 {
        return 0;
    }

    lines[1].split_whitespace().nth(3).and_then(|field| field.parse().ok()).unwrap_or(0)
}

pub fn gigabytes(bytes: i64) -> Decimal {
    let tenths = (bytes as f64 / 1073741824.0 * 10.0 + 0.5) as i64;

    Decimal(format!("{}.{}", tenths / 10, tenths % 10))
}

pub fn ss(out: &str) -> Vec<Port> {
    let mut ports = Vec::new();

    for line in out.split('\n') {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 4 || fields[0] != "LISTEN" {
            continue;
        }

        let Some(number) = port_of(fields[3]) else {
            continue;
        };

        let process = SS_PROCESS.captures(line).map(|found| found[1].to_string()).unwrap_or_default();

        ports.push(Port { port: number, process });
    }

    merge_ports(&ports)
}

pub fn netstat(out: &str) -> Vec<Port> {
    let mut ports = Vec::new();

    for line in out.split('\n') {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 6 || (fields[0] != "tcp" && fields[0] != "tcp6") || fields[5] != "LISTEN" {
            continue;
        }

        let Some(number) = port_of(fields[3]) else {
            continue;
        };

        let process = fields
            .get(6)
            .and_then(|program| program.split_once('/'))
            .map(|(_, name)| name.strip_suffix(':').unwrap_or(name).to_string())
            .unwrap_or_default();

        ports.push(Port { port: number, process });
    }

    merge_ports(&ports)
}

fn port_of(address: &str) -> Option<i64> {
    let (_, number) = address.rsplit_once(':')?;

    number.parse().ok().filter(|number| (1..=65535).contains(number))
}

/// The same port shows up once per address family; the process name is kept wherever it was readable.
pub fn merge_ports(ports: &[Port]) -> Vec<Port> {
    let mut processes: BTreeMap<i64, String> = BTreeMap::new();

    for port in ports {
        let process = processes.entry(port.port).or_insert_with(|| port.process.clone());
        if process.is_empty() {
            *process = port.process.clone();
        }
    }

    processes.into_iter().map(|(port, process)| Port { port, process }).collect()
}

pub fn users(raw: &[u8]) -> Vec<String> {
    let text = gocompat::utf8::lossy(raw);
    let mut users = Vec::new();

    for line in text.split('\n') {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() < 3 || fields[0] == "nobody" {
            continue;
        }

        if fields[2].parse::<i64>().is_ok_and(|uid| (1000..65000).contains(&uid)) {
            users.push(fields[0].to_string());
        }
    }

    users
}

#[derive(Deserialize)]
struct Report {
    modules: Option<Vec<Option<Module>>>,
}

#[derive(Deserialize)]
struct Module {
    id: Option<String>,
}

pub fn installed_modules(raw: &[u8]) -> Vec<String> {
    let Ok(report) = serde_json::from_str::<Report>(&gocompat::utf8::lossy(raw)) else {
        return Vec::new();
    };

    report.modules.into_iter().flatten().flatten().filter_map(|module| module.id).filter(|id| !id.is_empty()).collect()
}

pub fn agent_version(out: &str) -> String {
    let line = out.trim().split('\n').next().unwrap_or_default();

    line.split_whitespace().last().unwrap_or_default().to_string()
}
