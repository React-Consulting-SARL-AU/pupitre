use std::rc::Rc;

use agent_client::CallError;
use futures::channel::mpsc::UnboundedSender;
use gpui::{App, Global, Task};
use platform::EnrollmentSummary;

/// Electron's `AGENT_SEND_PHASES`, in the order the delivery walks them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendPhase {
    Reading,
    Enrolling,
    Sending,
    Starting,
}

impl SendPhase {
    pub const ALL: [Self; 4] = [
        Self::Reading,
        Self::Enrolling,
        Self::Sending,
        Self::Starting,
    ];
}

/// `sha256` is the server's own, read back after the write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivered {
    pub arch: String,
    pub sha256: String,
    pub bytes: u64,
    pub path: String,
    /// `None` on a development build with no account.
    pub enrollment: Option<EnrollmentSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Delivery {
    Idle,
    Sending(SendPhase),
    Sent(Delivered),
    Failed(CallError),
}

/// Electron's `install:agent-send`: the probe, the enrolment, the binary over SSH, then the agent's own enrolment.
/// `phases` is dropped when the task ends: the onboarding reads it to its end before the answer.
pub trait Courier {
    fn send(
        &self,
        server: &str,
        phases: UnboundedSender<SendPhase>,
        cx: &mut App,
    ) -> Task<Result<Delivered, CallError>>;
}

struct Provided(Rc<dyn Courier>);

impl Global for Provided {}

/// Whoever owns the enrolment and the SSH delivery lays it here once; the onboarding only asks.
pub fn provide(courier: Rc<dyn Courier>, cx: &mut App) {
    cx.set_global(Provided(courier));
}

pub fn courier(cx: &App) -> Option<Rc<dyn Courier>> {
    cx.try_global::<Provided>()
        .map(|provided| provided.0.clone())
}
