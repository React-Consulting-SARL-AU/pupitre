use ui::{StatusShape, Tone};

use super::progress::{ModuleStatus, StepEntry, StepStatus};
use crate::i18n::Install;

/// Who runs the steps: the same rows read "installing", "backing up" or "restoring".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wording {
    #[default]
    Install,
    Backup,
    Restore,
}

/// Each status has its own shape so the screen still reads in pure greys; tone only confirms it.
pub fn module_look(status: ModuleStatus) -> (StatusShape, Tone) {
    match status {
        ModuleStatus::Pending | ModuleStatus::Skip => (StatusShape::Empty, Tone::Neutral),
        ModuleStatus::Running => (StatusShape::Breathing, Tone::Neutral),
        ModuleStatus::Ok => (StatusShape::Filled, Tone::Ok),
        ModuleStatus::Fail => (StatusShape::Struck, Tone::Danger),
    }
}

pub fn module_said(words: &Install, status: ModuleStatus, wording: Wording) -> &'static str {
    match (wording, status) {
        (Wording::Backup, ModuleStatus::Running) => words.module_status_backing_up,
        (Wording::Backup, ModuleStatus::Ok) => words.module_status_backed_up,
        (Wording::Restore, ModuleStatus::Running) => words.module_status_restoring,
        (Wording::Restore, ModuleStatus::Ok) => words.module_status_restored,
        (_, ModuleStatus::Pending) => words.module_status_pending,
        (_, ModuleStatus::Running) => words.module_status_running,
        (_, ModuleStatus::Ok) => words.module_status_ok,
        (_, ModuleStatus::Skip) => words.module_status_skip,
        (_, ModuleStatus::Fail) => words.module_status_fail,
    }
}

/// A passed step that carries a message warned: ringed, so it does not read as a plain success.
pub fn step_look(step: &StepEntry, words: &Install) -> (StatusShape, Tone, &'static str) {
    let warned = step.status != StepStatus::Fail && step.message.is_some();

    if warned {
        return (StatusShape::Ringed, Tone::Warn, words.step_status_warned);
    }

    match step.status {
        StepStatus::Start => (
            StatusShape::Breathing,
            Tone::Neutral,
            words.step_status_start,
        ),
        StepStatus::Ok => (StatusShape::Filled, Tone::Ok, words.step_status_ok),
        StepStatus::Skip => (StatusShape::Empty, Tone::Neutral, words.step_status_skip),
        StepStatus::Fail => (StatusShape::Struck, Tone::Danger, words.step_status_fail),
    }
}
