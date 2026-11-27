use serde_json::{Value, json};

use super::{Answer, Demo};

/// The recorded machine as the agent's `probe` reports it: managed, up to date, its services installed.
fn probe(demo: &Demo) -> Value {
    let machine = &demo.recording.snapshot.machine;

    json!({
        "os": machine.os,
        "version": machine.version,
        "arch": machine.arch,
        "ram_mb": machine.ram_total_mb,
        "disk_free_gb": machine.disk_free_gb,
        "sudo": true,
        "docker": false,
        "panel": null,
        "agent_version": machine.agent_version,
        "installed_modules": demo
            .recording
            .snapshot
            .services
            .iter()
            .map(|service| service.id.clone())
            .collect::<Vec<_>>(),
        "ports": [],
        "verdict": {
            "level": "ready",
            "kind": "managed",
            "reasons": [],
            "fixes": [],
            "up_to_date": true,
        },
    })
}

pub fn answer(demo: &Demo, cmd: &str, _: &Value) -> Option<Answer> {
    match cmd {
        "probe" => Some(Ok(probe(demo))),
        "harden" => Some(Ok(json!({
            "next_user": "dev",
            "root_closed": true,
            "root_kept": false,
        }))),
        _ => None,
    }
}
