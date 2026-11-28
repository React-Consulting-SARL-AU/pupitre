use contract::StepStatus;
use modtest::FakeSys;
use modules::{Context, Error, StepError};

pub(crate) fn text(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

/// Present with some content, as Go's len(fake.Files[path]) != 0 reads it.
pub(crate) fn laid(fake: &FakeSys, path: &str) -> bool {
    fake.lock().files.get(path).is_some_and(|body| !body.is_empty())
}

pub(crate) fn present(fake: &FakeSys, path: &str) -> bool {
    fake.lock().files.contains_key(path)
}

pub(crate) fn commands(fake: &FakeSys) -> String {
    fake.lock().commands().join("\n")
}

pub(crate) fn no_step_failed(ctx: &Context) {
    for event in ctx.events() {
        assert_ne!(event.status, StepStatus::Fail, "step {} failed", event.step);
    }
}

pub(crate) fn every_step_skipped(ctx: &Context) {
    for event in ctx.events() {
        assert_eq!(event.status, StepStatus::Skip, "step {}: want skip", event.step);
    }
}

/// Mutations are cleared first, so whatever the body records is what the replay wrote.
pub(crate) fn untouched_by<T>(fake: &FakeSys, body: impl FnOnce() -> T) -> T {
    fake.lock().mutations.clear();

    let result = body();

    let mutations = fake.lock().mutations.clone();
    assert!(mutations.is_empty(), "a replay must not touch the machine:\n  {}", mutations.join("\n  "));

    result
}

pub(crate) fn step_error(error: &Error) -> &StepError {
    error.downcast_ref::<StepError>().unwrap_or_else(|| panic!("unexpected error: {error:?}"))
}

pub(crate) fn status_of(ctx: &Context, step: &str) -> Option<StepStatus> {
    ctx.events().into_iter().rev().find(|event| event.step == step).map(|event| event.status)
}
