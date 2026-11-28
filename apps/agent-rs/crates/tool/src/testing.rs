use contract::StepStatus;
use modtest::FakeSys;
use modules::Context;

/// What a test reads of a recorded command: sys::Command holds streams and cannot be cloned out of the fake.
#[derive(Debug)]
pub(crate) struct Call {
    pub user: String,
    pub argv: Vec<String>,
    pub env: Vec<String>,
    pub dir: String,
    pub stdin: Vec<u8>,
}

impl Call {
    pub(crate) fn line(&self) -> String {
        self.argv.join(" ")
    }
}

/// Go's FakeSys reads without a lock; these read through it.
pub(crate) trait Machine {
    fn env_value(&self, key: &str) -> String;
    fn commands(&self) -> Vec<String>;
}

impl Machine for FakeSys {
    fn env_value(&self, key: &str) -> String {
        self.lock().env_value(key)
    }

    fn commands(&self) -> Vec<String> {
        self.lock().commands()
    }
}

pub(crate) fn calls(fake: &FakeSys) -> Vec<Call> {
    fake.lock()
        .calls
        .iter()
        .map(|call| Call {
            user: call.user.clone(),
            argv: call.argv.clone(),
            env: call.env.clone(),
            dir: call.dir.clone(),
            stdin: call.stdin.clone(),
        })
        .collect()
}

pub(crate) fn last_call(fake: &FakeSys) -> Call {
    calls(fake).pop().expect("no command ran")
}

pub(crate) fn every_step_skipped(ctx: &Context) {
    for event in ctx.events() {
        assert_eq!(event.status, StepStatus::Skip, "step {}: want skip", event.step);
    }
}

pub(crate) fn untouched(fake: &FakeSys) {
    let mutations = fake.lock().mutations.clone();

    assert!(mutations.is_empty(), "a replay must not touch the machine:\n  {}", mutations.join("\n  "));
}

pub(crate) fn text(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|content| String::from_utf8_lossy(content).into_owned()).unwrap_or_default()
}

pub(crate) fn present(fake: &FakeSys, path: &str) -> bool {
    fake.lock().files.contains_key(path)
}
