use std::time::Instant;

use contract::Event;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStatus {
    Start,
    Ok,
    Skip,
    Fail,
}

impl StepStatus {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "start" => Some(Self::Start),
            "ok" => Some(Self::Ok),
            "skip" => Some(Self::Skip),
            "fail" => Some(Self::Fail),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Ok => "ok",
            Self::Skip => "skip",
            Self::Fail => "fail",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepEntry {
    pub step: String,
    pub status: StepStatus,
    pub ms: u64,
    pub replay: Option<String>,
    /// The raw line behind a `fail`, or the warning an `ok` carries.
    pub message: Option<String>,
    /// When a `start` was seen here, so its wait counts from then, not from the agent's `ms: 0`.
    pub since: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleStatus {
    Pending,
    Running,
    Ok,
    Skip,
    Fail,
}

impl ModuleStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Ok | Self::Skip | Self::Fail)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModuleProgress {
    pub id: String,
    pub status: ModuleStatus,
    pub ms: u64,
    pub steps: Vec<StepEntry>,
}

pub fn pending(modules: &[String]) -> Vec<ModuleProgress> {
    modules
        .iter()
        .map(|id| ModuleProgress {
            id: id.clone(),
            status: ModuleStatus::Pending,
            ms: 0,
            steps: Vec::new(),
        })
        .collect()
}

pub fn status_of(steps: &[StepEntry]) -> ModuleStatus {
    if steps.is_empty() {
        return ModuleStatus::Pending;
    }

    if steps.iter().any(|entry| entry.status == StepStatus::Start) {
        return ModuleStatus::Running;
    }

    if steps.iter().any(|entry| entry.status == StepStatus::Fail) {
        return ModuleStatus::Fail;
    }

    if steps.iter().all(|entry| entry.status == StepStatus::Skip) {
        ModuleStatus::Skip
    } else {
        ModuleStatus::Ok
    }
}

pub fn shaped(id: &str, steps: Vec<StepEntry>) -> ModuleProgress {
    let ms = steps
        .iter()
        .filter(|entry| entry.status != StepStatus::Start)
        .map(|entry| entry.ms)
        .sum();

    ModuleProgress {
        id: id.to_owned(),
        status: status_of(&steps),
        ms,
        steps,
    }
}

/// Closes the latest open step of that name, never an older one a lost event left open.
pub fn with_step(mut steps: Vec<StepEntry>, entry: StepEntry) -> Vec<StepEntry> {
    let open = steps.iter().rposition(|candidate| {
        candidate.step == entry.step && candidate.status == StepStatus::Start
    });

    match open {
        Some(index) if entry.status != StepStatus::Start => steps[index] = entry,
        _ => steps.push(entry),
    }

    steps
}

/// The answer ends the run: unclosed steps are dropped so a lost event never leaves a module spinning.
pub fn settled_by(module: &ModuleProgress, failed: bool) -> ModuleProgress {
    let closed = shaped(
        &module.id,
        module
            .steps
            .iter()
            .filter(|entry| entry.status != StepStatus::Start)
            .cloned()
            .collect(),
    );

    if failed {
        return ModuleProgress {
            status: ModuleStatus::Fail,
            ..closed
        };
    }

    if closed.status == ModuleStatus::Pending {
        ModuleProgress {
            status: ModuleStatus::Ok,
            ..closed
        }
    } else {
        closed
    }
}

pub fn record(modules: &mut Vec<ModuleProgress>, module: &str, entry: StepEntry) {
    if !modules.iter().any(|one| one.id == module) {
        modules.extend(pending(&[module.to_owned()]));
    }

    for one in modules.iter_mut().filter(|one| one.id == module) {
        *one = shaped(
            module,
            with_step(std::mem::take(&mut one.steps), entry.clone()),
        );
    }
}

pub fn step_of(event: &Event, now: Instant) -> Option<(String, StepEntry)> {
    if event.event != "step" {
        return None;
    }

    let module = event.text("module")?.to_owned();
    let step = event.text("step")?.to_owned();
    let status = StepStatus::parse(event.text("status")?)?;

    Some((
        module,
        StepEntry {
            step,
            status,
            ms: event
                .fields
                .get("ms")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            replay: event.text("replay").map(str::to_owned),
            message: event.text("message").map(str::to_owned),
            since: (status == StepStatus::Start).then_some(now),
        },
    ))
}

pub fn done_count(modules: &[ModuleProgress]) -> usize {
    modules
        .iter()
        .filter(|module| module.status.is_terminal())
        .count()
}

pub fn elapsed_ms(modules: &[ModuleProgress]) -> u64 {
    modules.iter().map(|module| module.ms).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(step: &str, status: StepStatus, ms: u64) -> StepEntry {
        StepEntry {
            step: step.to_owned(),
            status,
            ms,
            replay: None,
            message: None,
            since: None,
        }
    }

    #[test]
    fn a_closing_step_closes_the_last_one_opened_under_that_name() {
        let steps = vec![
            entry("install", StepStatus::Start, 0),
            entry("install", StepStatus::Start, 0),
        ];
        let closed = with_step(steps, entry("install", StepStatus::Ok, 40));

        assert_eq!(closed[0].status, StepStatus::Start);
        assert_eq!(closed[1].status, StepStatus::Ok);

        let single = with_step(
            vec![entry("a", StepStatus::Start, 0)],
            entry("a", StepStatus::Ok, 5),
        );

        assert_eq!(single, vec![entry("a", StepStatus::Ok, 5)]);
    }

    #[test]
    fn a_module_the_answer_catches_up_with_stops_running() {
        let open = shaped(
            "db.postgres",
            vec![
                entry("install-engine", StepStatus::Ok, 900),
                entry("create-roles", StepStatus::Start, 0),
            ],
        );

        assert_eq!(open.status, ModuleStatus::Running);

        let settled = settled_by(&open, false);

        assert_eq!(settled.status, ModuleStatus::Ok);
        assert_eq!(settled.steps.len(), 1);
        assert_eq!(settled_by(&open, true).status, ModuleStatus::Fail);
        assert_eq!(
            settled_by(&shaped("x", vec![entry("a", StepStatus::Skip, 0)]), false).status,
            ModuleStatus::Skip
        );
        assert_eq!(
            settled_by(&pending(&["silent".to_owned()])[0], false).status,
            ModuleStatus::Ok
        );
    }

    #[test]
    fn a_step_unknown_to_the_list_adds_its_module() {
        let mut modules = pending(&["core.system".to_owned()]);

        record(
            &mut modules,
            "runtime.node",
            entry("install-mise", StepStatus::Ok, 1200),
        );

        assert_eq!(modules.len(), 2);
        assert_eq!(modules[1].status, ModuleStatus::Ok);
        assert_eq!(elapsed_ms(&modules), 1200);
        assert_eq!(done_count(&modules), 1);
    }
}
