use std::collections::HashSet;
use std::time::{Duration, SystemTime};

use contract::Event;
use contract::instant::{millis_of, parse_millis};
use serde_json::{Map, Value, json};

/// `harden` writes no report, so resuming it would read the install's report in its place.
pub(crate) use contract::commands::RESUMABLE_COMMANDS as RESUMABLE;

pub(crate) fn step_key(event: &Event) -> Option<String> {
    if event.event != "step" {
        return None;
    }

    let status = event
        .fields
        .get("status")
        .map_or_else(String::new, |status| match status {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        });

    Some(format!(
        "{} {} {status}",
        event.text("module")?,
        event.text("step")?
    ))
}

/// A run still going writes an empty `finished_at`.
fn finished_at(report: &Value) -> Option<&str> {
    report["finished_at"]
        .as_str()
        .filter(|stamp| !stamp.is_empty())
}

fn stamped_after(stamp: Option<&str>, since: i64) -> bool {
    stamp.and_then(parse_millis).is_none_or(|at| at >= since)
}

/// A report begun or finished before the request went out belongs to another run.
pub(crate) fn report_of_run(report: &Value, sent_at: SystemTime, skew: Duration) -> bool {
    let since = millis_of(sent_at) - skew.as_millis() as i64;
    let finished = finished_at(report);

    stamped_after(report["started_at"].as_str(), since)
        && (finished.is_none() || stamped_after(finished, since))
}

/// id 0 marks an event rebuilt from the report rather than received on a channel.
pub(crate) fn replay_steps(
    report: &Value,
    delivered: &mut HashSet<String>,
    on_event: &mut dyn FnMut(Event),
) {
    let modules = report["modules"].as_array().map_or(&[][..], Vec::as_slice);

    for module in modules {
        let steps = module["steps"].as_array().map_or(&[][..], Vec::as_slice);

        for step in steps {
            let mut fields = Map::new();

            fields.insert("module".to_owned(), module["id"].clone());
            for key in ["step", "status", "ms", "replay", "message"] {
                if let Some(value) = step.get(key) {
                    fields.insert(key.to_owned(), value.clone());
                }
            }

            let event = Event {
                id: 0,
                event: "step".to_owned(),
                fields,
            };

            if let Some(key) = step_key(&event)
                && delivered.insert(key)
            {
                on_event(event);
            }
        }
    }
}

pub(crate) fn finished(report: &Value) -> Option<Value> {
    finished_at(report)?;

    Some(json!({
        "failed": report["failed"],
        "warned": report["warned"],
        "report_path": report["report_path"],
    }))
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;

    #[test]
    fn a_report_from_before_the_request_belongs_to_another_run() {
        let sent = UNIX_EPOCH + Duration::from_secs(1_788_523_200);
        let skew = Duration::from_secs(60);

        assert!(report_of_run(
            &json!({ "started_at": "2026-09-04T11:59:30Z" }),
            sent,
            skew
        ));
        assert!(!report_of_run(
            &json!({ "started_at": "2026-09-04T11:00:00Z" }),
            sent,
            skew
        ));
        assert!(!report_of_run(
            &json!({ "started_at": "2026-09-04T12:00:00Z", "finished_at": "2026-09-04T11:00:00Z" }),
            sent,
            skew
        ));
    }
}
