use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::plan::{FAILING_STEP, FAILS_ONCE, FAILURE, WARNING, WARNING_STEP, WARNS, steps_of};

const REPORT_PATH: &str = "/var/lib/pupitre/report.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunStep {
    pub step: String,
    pub ms: u64,
    pub fails: bool,
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunModule {
    pub id: String,
    pub steps: Vec<RunStep>,
}

/// One install as the machine lives it: decided at its start, so every channel reads the same run from the clock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub started: u64,
    /// How far into the run the link drops, when this run is the one that loses it.
    pub cut_after: Option<u64>,
    pub modules: Vec<RunModule>,
}

/// One step on the run's clock.
pub struct Beat<'a> {
    pub module: &'a str,
    pub step: &'a RunStep,
    pub begins: u64,
    pub ends: u64,
}

fn replay_of(module: &str) -> String {
    format!("sudo pupitred install --only={module}")
}

fn planned(module: &str, failing: bool) -> RunModule {
    let mut steps = Vec::new();

    for (step, ms) in steps_of(module) {
        let fails = failing && *step == FAILING_STEP;
        let warns = module == WARNS && *step == WARNING_STEP;
        let message = match (fails, warns) {
            (true, _) => Some(FAILURE.to_owned()),
            (false, true) => Some(WARNING.to_owned()),
            (false, false) => None,
        };

        steps.push(RunStep {
            step: (*step).to_owned(),
            ms: *ms,
            fails,
            message,
        });

        if fails {
            break;
        }
    }

    RunModule {
        id: module.to_owned(),
        steps,
    }
}

impl Run {
    /// `first_failure` is whether the failing module has not failed yet; `cuts` whether this run loses the link.
    pub fn plan(modules: &[String], started: u64, first_failure: bool, cuts: bool) -> Self {
        let modules: Vec<RunModule> = modules
            .iter()
            .map(|id| planned(id, first_failure && id == FAILS_ONCE))
            .collect();
        let mut run = Self {
            started,
            cut_after: None,
            modules,
        };

        if cuts {
            let second = run.modules.get(1).map(|one| one.id.clone());
            let midway = run
                .beats()
                .find(|beat| Some(beat.module) == second.as_deref())
                .map(|beat| beat.begins + beat.step.ms / 2);

            run.cut_after = midway;
        }

        run
    }

    pub fn beats(&self) -> impl Iterator<Item = Beat<'_>> {
        let mut clock = 0;

        self.modules.iter().flat_map(move |module| {
            module
                .steps
                .iter()
                .map(|step| {
                    let begins = clock;

                    clock += step.ms;

                    Beat {
                        module: &module.id,
                        step,
                        begins,
                        ends: clock,
                    }
                })
                .collect::<Vec<_>>()
        })
    }

    pub fn lasts(&self) -> u64 {
        self.beats().map(|beat| beat.step.ms).sum()
    }

    pub fn over(&self, now: u64) -> bool {
        now >= self.started + self.lasts()
    }

    fn failed_by(&self, elapsed: u64) -> Vec<&str> {
        self.beats()
            .filter(|beat| beat.step.fails && beat.ends <= elapsed)
            .map(|beat| beat.module)
            .collect()
    }

    fn warned_by(&self, elapsed: u64) -> Vec<&str> {
        self.beats()
            .filter(|beat| !beat.step.fails && beat.step.message.is_some() && beat.ends <= elapsed)
            .map(|beat| beat.module)
            .collect()
    }

    /// The answer the run ends on.
    pub fn verdict(&self) -> Value {
        let end = self.lasts();

        json!({
            "failed": self.failed_by(end),
            "warned": self.warned_by(end),
            "report_path": REPORT_PATH,
        })
    }

    /// The report as the agent rewrites it before every step: closed steps, then the one under way as `start`.
    pub fn report(&self, now: u64, stamp: impl Fn(u64) -> String) -> Value {
        let elapsed = now.saturating_sub(self.started);
        let failed = self.failed_by(elapsed);
        let warned = self.warned_by(elapsed);
        let mut modules: Vec<Value> = Vec::new();

        for module in &self.modules {
            let steps: Vec<Value> = self
                .beats()
                .filter(|beat| beat.module == module.id && beat.begins <= elapsed)
                .map(|beat| closed_or_open(&beat, elapsed))
                .collect();

            if steps.is_empty() {
                continue;
            }

            let status = if failed.contains(&module.id.as_str()) {
                "fail"
            } else if warned.contains(&module.id.as_str()) {
                "warn"
            } else {
                "ok"
            };

            modules.push(json!({ "id": module.id, "status": status, "steps": steps }));
        }

        let finished = if self.over(now) {
            stamp(self.started + self.lasts())
        } else {
            String::new()
        };

        json!({
            "agent_version": "2.7.0",
            "started_at": stamp(self.started),
            "finished_at": finished,
            "failed": failed,
            "warned": warned,
            "report_path": REPORT_PATH,
            "modules": modules,
        })
    }
}

fn closed_or_open(beat: &Beat, elapsed: u64) -> Value {
    if beat.ends > elapsed {
        return json!({ "step": beat.step.step, "status": "start", "ms": 0 });
    }

    closing(beat)
}

/// A closed step as both the event and the report carry it.
pub fn closing(beat: &Beat) -> Value {
    let mut step = json!({
        "step": beat.step.step,
        "status": if beat.step.fails { "fail" } else { "ok" },
        "ms": beat.step.ms,
    });

    if let Some(message) = &beat.step.message {
        step["message"] = json!(message);
    }

    if beat.step.fails {
        step["replay"] = json!(replay_of(beat.module));
    }

    step
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    fn stamp(ms: u64) -> String {
        format!("t{ms}")
    }

    #[test]
    fn a_run_under_way_reports_its_closed_steps_then_the_open_one() {
        let run = Run::plan(
            &chosen(&["core.system", "runtime.node"]),
            1_000,
            true,
            false,
        );
        let report = run.report(1_000 + 400, stamp);

        assert_eq!(report["finished_at"], "");
        assert_eq!(report["modules"].as_array().map(Vec::len), Some(1));
        assert_eq!(report["modules"][0]["steps"][0]["status"], "ok");
        assert_eq!(report["modules"][0]["steps"][1]["step"], "install-packages");
        assert_eq!(report["modules"][0]["steps"][1]["status"], "start");
        assert_eq!(
            report["modules"][0]["steps"].as_array().map(Vec::len),
            Some(2)
        );
    }

    #[test]
    fn the_failing_module_stops_at_its_step_with_the_replay_command_then_passes() {
        let first = Run::plan(&chosen(&["runtime.java"]), 0, true, false);
        let report = first.report(first.lasts(), stamp);
        let last = &report["modules"][0]["steps"][1];

        assert_eq!(first.modules[0].steps.len(), 2);
        assert_eq!(last["status"], "fail");
        assert_eq!(last["replay"], "sudo pupitred install --only=runtime.java");
        assert_eq!(report["failed"], json!(["runtime.java"]));
        assert_eq!(report["finished_at"], format!("t{}", first.lasts()));
        assert_eq!(first.verdict()["failed"], json!(["runtime.java"]));

        let again = Run::plan(&chosen(&["runtime.java"]), 0, false, false);

        assert_eq!(again.modules[0].steps.len(), 3);
        assert_eq!(again.verdict()["failed"], json!([]));
    }

    #[test]
    fn a_step_that_passes_with_a_message_warns_its_module() {
        let run = Run::plan(&chosen(&["editor.vscode"]), 0, true, false);

        assert_eq!(run.verdict()["warned"], json!(["editor.vscode"]));
        assert_eq!(
            run.report(run.lasts(), stamp)["modules"][0]["status"],
            "warn"
        );
    }

    #[test]
    fn the_link_drops_midway_through_the_second_module() {
        let run = Run::plan(&chosen(&["core.system", "runtime.node"]), 0, true, true);
        let first: u64 = steps_of("core.system").iter().map(|(_, ms)| ms).sum();

        assert_eq!(run.cut_after, Some(first + 550));
        assert_eq!(
            Run::plan(&chosen(&["core.system"]), 0, true, true).cut_after,
            None
        );
    }
}
