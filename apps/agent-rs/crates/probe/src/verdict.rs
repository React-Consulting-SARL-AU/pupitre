use i18n::t;
use serde::{Deserialize, Serialize};

use crate::{Decimal, Port};

pub const LEVEL_READY: &str = "ready";
pub const LEVEL_WARNING: &str = "warning";
pub const LEVEL_BLOCKED: &str = "blocked";

pub const KIND_BARE: &str = "bare";
pub const KIND_MANAGED: &str = "managed";
pub const KIND_OCCUPIED: &str = "occupied";
pub const KIND_INCOMPATIBLE: &str = "incompatible";

pub const MIN_RAM_MB: i64 = 4096;

pub const SUPPORTED_OS: &str = "ubuntu";
pub const SUPPORTED_VERSIONS: [&str; 2] = ["22.04", "24.04"];
pub const SUPPORTED_ARCH: [&str; 2] = ["amd64", "arm64"];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Verdict {
    pub level: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub up_to_date: Option<bool>,
    pub reasons: Vec<String>,
    pub fixes: Vec<String>,
}

/// probe.sh reads the same facts and computes the same verdict: the two must change together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    pub os: String,
    pub version: String,
    pub arch: String,
    pub ram_mb: i64,
    pub disk_free_gb: Decimal,
    pub sudo: bool,
    pub ports: Vec<Port>,
    pub docker: bool,
    pub panel: String,
    pub agent_version: String,
    pub users: Vec<String>,
    pub current: String,
}

pub fn decide(machine: &Machine) -> Verdict {
    let (reasons, fixes) = blockers(machine);
    if !reasons.is_empty() {
        return Verdict { level: LEVEL_BLOCKED.into(), kind: KIND_INCOMPATIBLE.into(), up_to_date: None, reasons, fixes };
    }

    if !machine.agent_version.is_empty() {
        return managed(machine);
    }

    let (reasons, fixes) = occupants(machine);
    if !reasons.is_empty() {
        return Verdict { level: LEVEL_WARNING.into(), kind: KIND_OCCUPIED.into(), up_to_date: None, reasons, fixes };
    }

    let bare = t!("probe.bare", &machine.os, &machine.version, &machine.arch, machine.ram_mb, &machine.disk_free_gb.0);

    Verdict { level: LEVEL_READY.into(), kind: KIND_BARE.into(), up_to_date: None, reasons: vec![bare], fixes: Vec::new() }
}

fn blockers(machine: &Machine) -> (Vec<String>, Vec<String>) {
    let mut reasons = Vec::new();
    let mut fixes = Vec::new();

    if machine.os != SUPPORTED_OS || !SUPPORTED_VERSIONS.contains(&machine.version.as_str()) {
        reasons.push(t!("probe.os.unsupported", label(&format!("{} {}", machine.os, machine.version))));
        fixes.push(t!("probe.os.unsupported.fix"));
    }

    if !SUPPORTED_ARCH.contains(&machine.arch.as_str()) {
        reasons.push(t!("probe.arch.unsupported", label(&machine.arch)));
        fixes.push(t!("probe.arch.unsupported.fix"));
    }

    if machine.ram_mb < MIN_RAM_MB {
        reasons.push(t!("probe.ram.low", machine.ram_mb, MIN_RAM_MB));
        fixes.push(t!("probe.ram.low.fix"));
    }

    if !machine.sudo {
        reasons.push(t!("probe.sudo.missing"));
        fixes.push(t!("probe.sudo.missing.fix"));
    }

    (reasons, fixes)
}

fn managed(machine: &Machine) -> Verdict {
    let up_to_date = machine.current.is_empty() || machine.agent_version == machine.current;

    if up_to_date {
        return Verdict {
            level: LEVEL_READY.into(),
            kind: KIND_MANAGED.into(),
            up_to_date: Some(true),
            reasons: vec![t!("probe.managed.upToDate", &machine.agent_version)],
            fixes: Vec::new(),
        };
    }

    Verdict {
        level: LEVEL_WARNING.into(),
        kind: KIND_MANAGED.into(),
        up_to_date: Some(false),
        reasons: vec![t!("probe.managed.behind", &machine.agent_version, &machine.current)],
        fixes: vec![t!("probe.managed.behind.fix")],
    }
}

fn occupants(machine: &Machine) -> (Vec<String>, Vec<String>) {
    let mut reasons = Vec::new();
    let mut fixes = Vec::new();

    if machine.docker {
        reasons.push(t!("probe.docker.present"));
        fixes.push(t!("probe.docker.present.fix"));
    }

    if !machine.panel.is_empty() {
        reasons.push(t!("probe.panel.present", &machine.panel));
        fixes.push(t!("probe.panel.present.fix"));
    }

    let web: Vec<&Port> = machine.ports.iter().filter(|port| port.port == 80 || port.port == 443).collect();

    for port in &web {
        if port.process.is_empty() {
            reasons.push(t!("probe.port.taken", port.port));
        } else {
            reasons.push(t!("probe.port.taken.by", port.port, &port.process));
        }
    }

    if !web.is_empty() {
        fixes.push(t!("probe.ports.web.fix"));
    }

    if !machine.users.is_empty() {
        reasons.push(t!("probe.users.present", machine.users.join(", ")));
        fixes.push(t!("probe.users.present.fix"));
    }

    (reasons, fixes)
}

fn label(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return t!("probe.label.unknown");
    }

    trimmed.to_string()
}
