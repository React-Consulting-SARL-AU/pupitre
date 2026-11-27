use std::thread::sleep;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Answer, Demo, live_services};

/// Each demo hardening step takes about this long, as a fast machine would.
const STEP_PACE: Duration = Duration::from_millis(700);

const HARDEN_STEPS: [(&str, &str); 6] = [
    ("protect-links", "skip"),
    ("check-authorized-keys", "ok"),
    ("write-sshd-fragment", "ok"),
    ("validate-sshd-config", "ok"),
    ("reload-sshd", "ok"),
    ("confirm-sshd-config", "ok"),
];

const SUDO_STEPS: [(&str, &str); 4] = [
    ("check-sshd-passwords", "ok"),
    ("check-agent-binary", "ok"),
    ("set-password", "ok"),
    ("restrict-sudo", "ok"),
];

/// The machine as the agent's `probe` reports it: managed, up to date, the services installed so far.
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
        "installed_modules": live_services(demo)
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

/// The module's steps as the agent streams them, a start then its outcome, paced on a live channel.
fn walk(demo: &Demo, steps: &[(&str, &str)]) {
    for (step, outcome) in steps {
        for status in ["start", outcome] {
            demo.events.emit(json!({
                "event": "step",
                "module": "core.hardening",
                "step": step,
                "status": status,
                "ms": 0,
            }));
        }

        if demo.events.paced() {
            sleep(STEP_PACE);
        }
    }
}

pub fn answer(demo: &Demo, cmd: &str, _: &Value) -> Option<Answer> {
    match cmd {
        "probe" => Some(Ok(probe(demo))),
        "harden" => {
            walk(demo, &HARDEN_STEPS);

            Some(Ok(json!({
                "next_user": "dev",
                "root_closed": true,
                "root_kept": false,
            })))
        }
        "harden.sudo" => {
            walk(demo, &SUDO_STEPS);

            Some(Ok(json!({ "sudo": "password" })))
        }
        _ => None,
    }
}
