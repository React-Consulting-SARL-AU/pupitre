use std::thread::sleep;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Answer, Demo};

const REVISION: u64 = 10;
const LINE_PACE: Duration = Duration::from_millis(400);

const UPGRADE_LINES: [&str; 4] = [
    "fetching pupitred 2.8.0 for amd64",
    "signature checked",
    "binary swapped by rename",
    "restarting pupitred.service",
];

fn said(demo: &Demo, lines: &[&str]) {
    for line in lines {
        demo.events.emit(json!({ "event": "log", "line": line }));

        if demo.events.paced() {
            sleep(LINE_PACE);
        }
    }
}

fn upgraded(demo: &Demo, params: &Value) -> Value {
    said(demo, &UPGRADE_LINES);

    json!({
        "previous_version": demo.recording.snapshot.machine.agent_version,
        "version": params["version"],
        "restarting": true,
    })
}

fn modules(demo: &Demo, params: &Value) -> Value {
    let modules: Vec<String> = params["modules"]
        .as_array()
        .map(|ids| {
            ids.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    for module in &modules {
        for status in ["start", "ok"] {
            demo.events.emit(json!({
                "event": "step", "module": module, "step": "upgrade", "status": status, "ms": 0,
            }));
        }
    }

    json!({ "failed": [], "warned": [], "report_path": "/var/lib/pupitre/reports/upgrade.json" })
}

pub fn answer(demo: &Demo, cmd: &str, params: &Value) -> Option<Answer> {
    match cmd {
        "agent.upgrade" => Some(Ok(upgraded(demo, params))),
        "agent.migrate" => Some(Ok(json!({
            "revision": REVISION,
            "expected": REVISION,
            "state": "current",
            "applied": [],
            "pending": [],
        }))),
        "upgrade" => Some(Ok(modules(demo, params))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::agent::recording;
    use crate::demo::events::Silent;

    #[test]
    fn the_demo_agent_upgrades_then_migrates_nothing() {
        let state = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let held = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let demo = Demo {
            server: "demo-atelier",
            recording: &held,
            state: state.path(),
            events: &Silent,
        };

        let upgrade = answer(&demo, "agent.upgrade", &json!({ "version": "2.8.0" }));
        let migrate = answer(&demo, "agent.migrate", &Value::Null);

        assert!(matches!(upgrade, Some(Ok(value)) if value["version"] == "2.8.0"));
        assert!(matches!(migrate, Some(Ok(value)) if value["state"] == "current"));
    }
}
