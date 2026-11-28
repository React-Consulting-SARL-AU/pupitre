use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Answer, Demo};

const PROCESSES: &str = include_str!("../../../demo/activity/processes.json");

/// The pids a gesture stopped, one per line, so the next `processes.list` no longer lists them.
fn stopped_file(demo: &Demo) -> PathBuf {
    demo.state.join(format!("{}__stopped", demo.server))
}

fn stopped(demo: &Demo) -> Vec<i64> {
    std::fs::read_to_string(stopped_file(demo))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect()
}

fn recorded() -> Value {
    serde_json::from_str(PROCESSES).unwrap_or(Value::Null)
}

/// A stubborn process outlives a polite stop, so the screen offers to force it.
fn stubborn(pid: i64) -> bool {
    recorded()["stubborn"]
        .as_array()
        .is_some_and(|pids| pids.iter().any(|held| held.as_i64() == Some(pid)))
}

pub fn answer(demo: &Demo, cmd: &str, params: &Value) -> Option<Answer> {
    match cmd {
        "processes.list" => {
            let gone = stopped(demo);
            let processes: Vec<Value> = recorded()[demo.server]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|process| {
                    process["pid"]
                        .as_i64()
                        .is_none_or(|pid| !gone.contains(&pid))
                })
                .collect();

            Some(Ok(json!({ "processes": processes })))
        }
        "process.kill" => {
            let pid = params["pid"].as_i64().unwrap_or_default();
            let forced = params["force"].as_bool().unwrap_or(false);

            if forced || !stubborn(pid) {
                let mut gone = stopped(demo);

                gone.push(pid);

                let lines: Vec<String> = gone.iter().map(i64::to_string).collect();
                let _ = std::fs::write(stopped_file(demo), lines.join("\n"));
            }

            Some(Ok(json!({ "done": true })))
        }
        "sessions.clean" => Some(Ok(json!({ "killed": 0 }))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::agent::recording;
    use crate::demo::events::Silent;

    #[test]
    fn a_stubborn_process_stays_listed_until_it_is_forced() {
        let state = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let held = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let demo = Demo {
            server: "demo-atelier",
            recording: &held,
            state: state.path(),
            events: &Silent,
        };
        let listed = |demo: &Demo| {
            answer(demo, "processes.list", &json!({}))
                .and_then(Result::ok)
                .map(|result| result["processes"].as_array().map_or(0, Vec::len))
                .unwrap_or_default()
        };

        let before = listed(&demo);

        answer(&demo, "process.kill", &json!({ "pid": 61234 }));
        assert_eq!(listed(&demo), before);

        answer(
            &demo,
            "process.kill",
            &json!({ "pid": 61234, "force": true }),
        );
        answer(&demo, "process.kill", &json!({ "pid": 1187 }));
        assert_eq!(listed(&demo), before - 2);
    }
}
