use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use agent_client::CallError;
use contract::schema::ProbeResult;
use futures::channel::mpsc::UnboundedSender;
use gpui::{App, Task};
use platform::{EnrollmentSummary, ReleaseChannel};

use super::delivery::{Courier, Delivered, SendPhase};
use crate::demo::RECORDINGS;

const BARE_PROBE: &str = include_str!("../../../demo/onboarding/bare-probe.json");

/// Each phase of a demo delivery lasts this long, about what a real one takes on a fast link.
const PACE: Duration = Duration::from_millis(1400);

/// The servers added during a demo run: bare until their agent was "sent", then answering as the others.
pub struct DemoMachines {
    delivered: Rc<RefCell<HashSet<String>>>,
    pace: Duration,
}

impl DemoMachines {
    pub fn new() -> Self {
        Self::paced(PACE)
    }

    pub fn paced(pace: Duration) -> Self {
        Self {
            delivered: Rc::default(),
            pace,
        }
    }

    /// The report of a machine nothing was installed on yet; `None` once it has an agent to ask.
    pub fn bare(&self, server: &str) -> Option<ProbeResult> {
        let recorded = RECORDINGS.iter().any(|(id, _)| *id == server);

        if recorded || self.delivered.borrow().contains(server) {
            return None;
        }

        serde_json::from_str(BARE_PROBE).ok()
    }
}

impl Courier for DemoMachines {
    fn send(
        &self,
        server: &str,
        phases: UnboundedSender<SendPhase>,
        cx: &mut App,
    ) -> Task<Result<Delivered, CallError>> {
        let delivered = self.delivered.clone();
        let pace = self.pace;
        let server = server.to_owned();

        cx.spawn(async move |cx| {
            for phase in SendPhase::ALL {
                let _ = phases.unbounded_send(phase);
                cx.background_executor().timer(pace).await;
            }

            delivered.borrow_mut().insert(server.clone());

            Ok(Delivered {
                arch: "amd64".to_owned(),
                sha256: "9f2c4e81b07d3a6f5e12c8d94b3a70e6f1d25c8b9a4e037f6c1d82b5e9a0f437"
                    .to_owned(),
                bytes: 14_862_336,
                path: "/usr/local/bin/pupitred".to_owned(),
                enrollment: Some(EnrollmentSummary {
                    server_id: server.replacen("srv-", "srv_", 1),
                    version: env!("CARGO_PKG_VERSION").to_owned(),
                    channel: ReleaseChannel::Stable,
                    available: true,
                }),
            })
        })
    }
}
