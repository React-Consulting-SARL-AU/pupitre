//! The catalogue the demo declares and its installs: a run is decided at its start and read from the clock,
//! so the channel that streams it, the one that reads its report and the one that comes back after a cut agree.

mod plan;
mod run;

use std::io;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use contract::{Service, ServiceState};
use serde_json::{Value, json};

use self::plan::FAILS_ONCE;
use self::run::{Run, closing};
use super::{Answer, Demo, Refused};
use crate::demo::now_ms;
use crate::views::catalog::DEMO_CATALOG;

const RUN: &str = "install-run.json";
const INSTALLED: &str = "installed.json";
const FAILED_ONCE: &str = "install-failed-once";
const CUT_ONCE: &str = "install-cut-once";
const DOWN_UNTIL: &str = "down-until";
/// How long the server stays out of reach after the demo's cut: short enough for the client's first
/// reconnection round to get through, or it waits its longest backoff before the next one.
const DOWN_MS: u64 = 1200;
const REBOOT: &str = "reboot";
/// The agent still answers this long after a restart is asked, as a real one does.
const REBOOT_GOES_MS: u64 = 2000;
const REBOOT_MS: u64 = 10_000;
const TICK: Duration = Duration::from_millis(50);

pub fn answer(demo: &Demo, cmd: &str, _: &Value) -> Option<Answer> {
    match cmd {
        "catalog" => Some(Ok(serde_json::from_str(DEMO_CATALOG).unwrap_or(Value::Null))),
        "install.check" => Some(Ok(json!({ "problems": [], "warnings": [] }))),
        "report" => Some(Ok(report(demo))),
        _ => None,
    }
}

fn folder(state: &Path, server: &str) -> PathBuf {
    state.join(server)
}

fn held(demo: &Demo) -> Option<Run> {
    let text = std::fs::read_to_string(folder(demo.state, demo.server).join(RUN)).ok()?;

    serde_json::from_str(&text).ok()
}

fn stamp(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|moment| moment.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

/// True the first time only: the mark is left for every later run of this demo.
fn first_time(folder: &Path, mark: &str) -> bool {
    let path = folder.join(mark);

    if path.exists() {
        return false;
    }

    std::fs::write(path, "").is_ok()
}

fn kept(folder: &Path) -> Vec<String> {
    std::fs::read_to_string(folder.join(INSTALLED))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The modules a run has finished without a failure by `now`.
fn passed(run: &Run, now: u64) -> Vec<String> {
    let elapsed = now.saturating_sub(run.started);

    run.modules
        .iter()
        .filter(|module| {
            run.beats()
                .filter(|beat| beat.module == module.id)
                .all(|beat| beat.ends <= elapsed && !beat.step.fails)
        })
        .map(|module| module.id.clone())
        .collect()
}

/// What the installs of this demo added to the server, the run under way included as it settles.
pub fn installed(demo: &Demo) -> Vec<String> {
    let mut ids = kept(&folder(demo.state, demo.server));

    for id in held(demo).map_or_else(Vec::new, |run| passed(&run, now_ms())) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }

    ids
}

/// The services those installs added, as the snapshot would declare them.
pub fn installed_services(demo: &Demo) -> Vec<Service> {
    let catalog: Value = serde_json::from_str(DEMO_CATALOG).unwrap_or(Value::Null);
    let manifests = catalog["modules"].as_array().cloned().unwrap_or_default();

    installed(demo)
        .into_iter()
        .filter_map(|id| {
            let manifest = manifests.iter().find(|one| one["id"] == id.as_str())?;
            let runs = manifest["runs"].as_bool();

            serde_json::from_value(json!({
                "id": id,
                "name": manifest["name"],
                "state": if runs == Some(true) { ServiceState::Running } else { ServiceState::Stopped },
                "configured": true,
                "runs": runs,
            }))
            .ok()
        })
        .collect()
}

fn begin(demo: &Demo, modules: &[String]) -> Run {
    let folder = folder(demo.state, demo.server);
    let now = now_ms();
    let mut before = kept(&folder);

    let _ = std::fs::create_dir_all(&folder);

    for id in held(demo).map_or_else(Vec::new, |run| passed(&run, now)) {
        if !before.contains(&id) {
            before.push(id);
        }
    }

    let _ = std::fs::write(folder.join(INSTALLED), json!(before).to_string());

    let fails = modules.iter().any(|id| id == FAILS_ONCE) && first_time(&folder, FAILED_ONCE);
    let cuts = modules.len() > 1 && first_time(&folder, CUT_ONCE);
    let run = Run::plan(modules, now, fails, cuts);

    let _ = std::fs::write(folder.join(RUN), json!(run).to_string());

    run
}

fn wait_until(moment: u64) {
    while now_ms() < moment {
        sleep(TICK.min(Duration::from_millis(moment - now_ms().min(moment))));
    }
}

fn tell(demo: &Demo, event: Value) -> io::Result<()> {
    if demo.events.emit(event) {
        Ok(())
    } else {
        Err(io::ErrorKind::BrokenPipe.into())
    }
}

/// Streams the run step by step at its own pace. An error means the link dropped and the process must end:
/// a channel that left, or the demo's one cut, midway while the run goes on.
pub fn install(demo: &Demo, params: &Value) -> io::Result<Answer> {
    if held(demo).is_some_and(|run| !run.over(now_ms())) {
        return Ok(Err(Refused {
            code: "busy",
            message: "an installation is in progress".to_owned(),
            fix: Some("Wait for the installation to finish.".to_owned()),
        }));
    }

    let modules: Vec<String> = params["modules"]
        .as_array()
        .map(|ids| {
            ids.iter()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let run = begin(demo, &modules);

    for beat in run.beats() {
        tell(
            demo,
            json!({
                "event": "step", "module": beat.module, "step": beat.step.step, "status": "start", "ms": 0
            }),
        )?;

        if let Some(cut) = run.cut_after.filter(|cut| *cut < beat.ends) {
            wait_until(run.started + cut);

            let back = now_ms() + DOWN_MS;
            let _ = std::fs::write(
                folder(demo.state, demo.server).join(DOWN_UNTIL),
                back.to_string(),
            );

            return Err(io::Error::other("the link dropped"));
        }

        wait_until(run.started + beat.ends);

        if beat.step.fails {
            for line in beat.step.message.iter().flat_map(|message| message.lines()) {
                tell(demo, json!({ "event": "log", "line": line }))?;
            }
        }

        let mut event = closing(&beat);

        event["event"] = json!("step");
        event["module"] = json!(beat.module);
        tell(demo, event)?;
    }

    Ok(Ok(run.verdict()))
}

pub fn reboot(state: &Path, server: &str) {
    let folder = folder(state, server);

    let _ = std::fs::create_dir_all(&folder);
    let _ = std::fs::write(folder.join(REBOOT), now_ms().to_string());
}

fn reboot_asked(state: &Path, server: &str) -> Option<u64> {
    std::fs::read_to_string(folder(state, server).join(REBOOT))
        .ok()
        .and_then(|text| text.trim().parse().ok())
}

pub fn rebooting(state: &Path, server: &str) -> bool {
    reboot_asked(state, server)
        .map(|asked| now_ms().saturating_sub(asked))
        .is_some_and(|elapsed| (REBOOT_GOES_MS..REBOOT_MS).contains(&elapsed))
}

/// The machine's uptime once a restart of this demo is over.
pub fn uptime_since_reboot(state: &Path, server: &str) -> Option<u64> {
    let elapsed = now_ms().saturating_sub(reboot_asked(state, server)?);

    elapsed.checked_sub(REBOOT_MS).map(|since| since / 1000)
}

/// Whether the demo's cut still keeps this server out of reach: a channel opened now must fail as ssh would.
pub fn link_down(state: &Path, server: &str) -> bool {
    if rebooting(state, server) {
        return true;
    }

    std::fs::read_to_string(folder(state, server).join(DOWN_UNTIL))
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .is_some_and(|back| now_ms() < back)
}

fn report(demo: &Demo) -> Value {
    match held(demo) {
        Some(run) => run.report(now_ms(), stamp),
        None => json!({
            "agent_version": "2.7.0", "started_at": "", "finished_at": "",
            "failed": [], "warned": [], "report_path": "", "modules": []
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::events::Kept;
    use crate::demo::recording;
    use crate::views::catalog::manifest::CatalogView;

    #[test]
    fn the_demo_catalogue_reads_as_the_screen_reads_it() {
        let view: Result<CatalogView, _> = serde_json::from_str(DEMO_CATALOG);

        assert!(view.is_ok_and(|view| view.modules.len() == 12 && view.presets.len() == 3));
    }

    #[test]
    fn an_install_streams_its_steps_then_a_second_one_waits_and_the_server_gains_the_service() {
        let state = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let recording = recording("demo-labo").unwrap_or_else(|| panic!("no recording"));
        let kept = Kept::default();
        let demo = Demo {
            server: "demo-labo",
            recording: &recording,
            state: state.path(),
            events: &kept,
        };
        let answer = install(&demo, &json!({ "modules": ["tool.legacy"] }));
        let told = kept.0.borrow();

        let verdict = answer
            .unwrap_or_else(|error| panic!("{error}"))
            .unwrap_or_else(|refused| panic!("{}", refused.message));

        assert_eq!(verdict["failed"], json!([]));
        assert_eq!(told.len(), 4);
        assert_eq!(told[0]["status"], "start");
        assert_eq!(told[1]["status"], "ok");
        assert_eq!(told[1]["module"], "tool.legacy");
        assert_eq!(installed(&demo), vec!["tool.legacy".to_owned()]);
        assert_eq!(installed_services(&demo).len(), 1);
        assert_ne!(report(&demo)["finished_at"], "");
    }

    #[test]
    fn the_first_install_of_several_loses_the_link_and_the_report_carries_on() {
        let state = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let recording = recording("demo-labo").unwrap_or_else(|| panic!("no recording"));
        let kept = Kept::default();
        let demo = Demo {
            server: "demo-labo",
            recording: &recording,
            state: state.path(),
            events: &kept,
        };
        let params = json!({ "modules": ["tool.legacy", "tool.other"] });
        let cut = install(&demo, &params);

        assert!(cut.is_err());
        assert!(link_down(state.path(), "demo-labo"));
        assert_eq!(report(&demo)["finished_at"], "");

        let busy = install(&demo, &params);

        assert!(busy.is_ok_and(|answer| answer.is_err_and(|refused| refused.code == "busy")));
    }
}
