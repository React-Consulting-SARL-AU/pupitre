use std::path::PathBuf;

use contract::{Service, ServiceState};
use serde_json::{Value, json};

use super::catalog::installed_services;
use super::{Answer, Demo, Refused};
use crate::demo::events::{line, pause};
use crate::demo::logs::{Dice, seed_of};
use crate::demo::now_ms;
use crate::views::services::{PAIR_COMMAND, T3CODE};

const T3CODE_PORT: u16 = 3773;
const JOURNAL_TAIL: usize = 24;
const JOURNAL_EVERY_MS: u64 = 1800;

/// What a gesture left for this service, so the beat and the next status read the same.
fn trace(demo: &Demo, id: &str) -> PathBuf {
    demo.state.join(demo.server).join(format!("service__{id}"))
}

fn live(demo: &Demo, recorded: &Service) -> Service {
    let mut service = recorded.clone();

    match std::fs::read_to_string(trace(demo, &recorded.id)).as_deref() {
        Ok("running") => service.state = ServiceState::Running,
        Ok("stopped") => service.state = ServiceState::Stopped,
        _ => {}
    }

    service
}

/// The recording's services, then the ones this demo's installs added.
fn known(demo: &Demo) -> Vec<Service> {
    let mut known = demo.recording.snapshot.services.clone();

    for added in installed_services(demo) {
        if !known.iter().any(|service| service.id == added.id) {
            known.push(added);
        }
    }

    known
}

/// The services of the server as the gestures left them, for the snapshot the beat reads.
pub fn services(demo: &Demo) -> Vec<Service> {
    known(demo)
        .iter()
        .map(|service| live(demo, service))
        .collect()
}

/// A recording carries no unit: every service that runs continuously is given one, as systemd would name it.
fn status(service: &Service) -> Value {
    json!({
        "id": service.id,
        "name": service.name,
        "state": service.state,
        "configured": service.configured.unwrap_or(true),
        "runs": service.runs,
        "version": service.version,
        "port": service.port,
        "unit": (service.runs == Some(true)).then(|| format!("{}.service", service.id.replace('.', "-"))),
        "credentials": {},
    })
}

fn journal_says(id: &str, dice: &mut Dice) -> String {
    let count = 1 + dice.next(40);

    if id.contains("postgres") {
        match dice.next(3) {
            0 => "LOG:  checkpoint starting: time".to_owned(),
            1 => format!("LOG:  checkpoint complete: wrote {count} buffers"),
            _ => "LOG:  connection authorized: user=app database=app".to_owned(),
        }
    } else if id.contains("redis") {
        match dice.next(2) {
            0 => format!("* {count} changes in 60 seconds. Saving..."),
            _ => "* DB saved on disk".to_owned(),
        }
    } else if id.contains("mysql") || id.contains("mariadb") {
        format!(
            "[Note] Aborted connection {count} to db: 'app' user: 'app' (Got timeout reading communication packets)"
        )
    } else {
        format!("health check answered in {count} ms")
    }
}

/// As journalctl prints it: the time, the host, the unit's process, then what it said.
fn journal_line(service: &Service, server: &str, dice: &mut Dice, at: u64) -> String {
    let time = chrono::DateTime::from_timestamp_millis(i64::try_from(at).unwrap_or_default())
        .map(|moment| moment.format("%b %d %H:%M:%S").to_string())
        .unwrap_or_default();
    let process = service.id.rsplit('.').next().unwrap_or_default();
    let pid = 800 + seed_of(&service.id) % 400;

    format!(
        "{time} {server} {process}[{pid}]: {}",
        journal_says(&service.id, dice)
    )
}

/// The tail, then for a follow a line now and then for as long as the service runs and the page listens.
fn logs(demo: &Demo, recorded: &Service, params: &Value) -> Answer {
    let wanted = params["lines"]
        .as_u64()
        .map_or(JOURNAL_TAIL, |lines| (lines as usize).min(JOURNAL_TAIL));
    let now = now_ms();
    let mut dice = Dice::new(seed_of(&recorded.id));
    let tail: Vec<String> = (0..wanted)
        .map(|back| {
            let at = now - (wanted - back) as u64 * JOURNAL_EVERY_MS;

            journal_line(recorded, demo.server, &mut dice, at)
        })
        .collect();

    if params["follow"] != true {
        return Ok(json!({ "lines": tail }));
    }

    for said in &tail {
        line(demo.events, said);
    }

    while demo.events.paced() {
        pause(demo.events, JOURNAL_EVERY_MS);

        let running = live(demo, recorded).state == ServiceState::Running;
        let said = journal_line(recorded, demo.server, &mut dice, now_ms());

        if running && !line(demo.events, &said) {
            break;
        }
    }

    Ok(json!({ "lines": [] }))
}

/// The address points at the demo's own loopback, so nothing on it answers T3 Code.
fn pairing(demo: &Demo) -> Answer {
    let Some(t3code) = known(demo).into_iter().find(|service| service.id == T3CODE) else {
        return Err(Refused {
            code: "service_not_found",
            message: "T3 Code is not installed on this server.".to_owned(),
            fix: Some("Install T3 Code from the catalogue.".to_owned()),
        });
    };
    let port = t3code.port.unwrap_or(T3CODE_PORT);
    let expires = chrono::Utc::now() + chrono::Duration::minutes(5);

    Ok(json!({
        "url": format!("http://127.0.0.1:{port}/pair#token=demo"),
        "expires_at": expires.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    }))
}

pub fn answer(demo: &Demo, cmd: &str, params: &Value) -> Option<Answer> {
    if cmd == PAIR_COMMAND {
        return Some(pairing(demo));
    }

    let wanted = match cmd {
        "service.status" | "service.logs" => None,
        "service.start" | "service.restart" => Some(ServiceState::Running),
        "service.stop" => Some(ServiceState::Stopped),
        _ => return None,
    };
    let id = params["id"].as_str().unwrap_or_default();
    let known = known(demo);
    let Some(recorded) = known.iter().find(|service| service.id == id) else {
        return Some(Err(Refused {
            code: "module_not_found",
            message: format!("no service {id} on this server"),
            fix: None,
        }));
    };

    if cmd == "service.logs" {
        return Some(logs(demo, recorded, params));
    }

    if let Some(state) = wanted {
        let _ = std::fs::create_dir_all(demo.state.join(demo.server));
        let _ = std::fs::write(trace(demo, id), state.as_str());
    }

    Some(Ok(status(&live(demo, recorded))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::agent::recording;
    use crate::demo::events::Kept;

    #[test]
    fn a_followed_journal_sends_its_tail_as_log_events() {
        let state = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let held = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let kept = Kept::default();
        let demo = Demo {
            server: "demo-atelier",
            recording: &held,
            state: state.path(),
            events: &kept,
        };
        let Some(service) = held.snapshot.services.first() else {
            panic!("the atelier records no service");
        };

        let read = answer(
            &demo,
            "service.logs",
            &json!({ "id": service.id, "lines": 5 }),
        );
        let followed = answer(
            &demo,
            "service.logs",
            &json!({ "id": service.id, "lines": 5, "follow": true }),
        );
        let sent = kept.0.borrow();

        assert!(
            matches!(read, Some(Ok(ref value)) if value["lines"].as_array().map(Vec::len) == Some(5))
        );
        assert!(matches!(followed, Some(Ok(_))));
        assert_eq!(sent.len(), 5);
        assert_eq!(sent[0]["event"], "log");
        assert!(
            sent[0]["line"]
                .as_str()
                .is_some_and(|said| said.contains("demo-atelier"))
        );
    }
}
