use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::app_tools::ApprovalRequest;

/// An unanswered dialog is a refusal after this long, as in the Electron app.
pub const CONFIRM_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub id: u64,
    pub request: ApprovalRequest,
}

struct Waiting {
    pending: Pending,
    answer: Sender<bool>,
}

#[derive(Default)]
struct Queue {
    next: u64,
    waiting: Vec<Waiting>,
}

/// Between the MCP threads, which wait for an answer, and the window, which shows the oldest request and answers it.
#[derive(Clone, Default)]
pub struct Approvals {
    queue: Arc<Mutex<Queue>>,
}

impl Approvals {
    /// Blocks the calling MCP thread until the owner answers, the timeout passes or nobody can be asked.
    pub fn ask(&self, request: ApprovalRequest, timeout: Duration) -> bool {
        let (answer, answered) = channel();
        let Ok(mut queue) = self.queue.lock() else {
            return false;
        };

        queue.next += 1;

        let id = queue.next;

        queue.waiting.push(Waiting {
            pending: Pending { id, request },
            answer,
        });
        drop(queue);

        let allowed = answered.recv_timeout(timeout).unwrap_or(false);

        self.forget(id);

        allowed
    }

    fn forget(&self, id: u64) {
        if let Ok(mut queue) = self.queue.lock() {
            queue.waiting.retain(|waiting| waiting.pending.id != id);
        }
    }

    /// The request the window should show now: the oldest still waiting.
    pub fn current(&self) -> Option<Pending> {
        self.queue
            .lock()
            .ok()
            .and_then(|queue| queue.waiting.first().map(|waiting| waiting.pending.clone()))
    }

    pub fn answer(&self, id: u64, allowed: bool) {
        let Ok(mut queue) = self.queue.lock() else {
            return;
        };

        if let Some(index) = queue
            .waiting
            .iter()
            .position(|waiting| waiting.pending.id == id)
        {
            let waiting = queue.waiting.remove(index);
            let _ = waiting.answer.send(allowed);
        }
    }

    /// At quit every request still open is refused; in the background a request brings a window forward instead.
    pub fn refuse_all(&self) {
        if let Ok(mut queue) = self.queue.lock() {
            for waiting in queue.waiting.drain(..) {
                let _ = waiting.answer.send(false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    fn request(title: &str) -> ApprovalRequest {
        ApprovalRequest {
            tool: "project_remove",
            server_id: "srv_1".into(),
            server_name: "mclovin".into(),
            title: title.into(),
            detail: String::new(),
        }
    }

    fn wait_for_pending(approvals: &Approvals) -> Pending {
        loop {
            if let Some(pending) = approvals.current() {
                return pending;
            }

            thread::yield_now();
        }
    }

    #[test]
    fn the_owners_answer_reaches_the_waiting_call() {
        let approvals = Approvals::default();
        let asking = approvals.clone();
        let call =
            thread::spawn(move || asking.ask(request("Remove shop?"), Duration::from_secs(10)));

        let pending = wait_for_pending(&approvals);
        assert_eq!(pending.request.title, "Remove shop?");

        approvals.answer(pending.id, true);

        assert!(call.join().unwrap_or(false));
        assert_eq!(approvals.current(), None);
    }

    #[test]
    fn an_unanswered_request_is_refused_after_the_timeout() {
        let approvals = Approvals::default();

        assert!(!approvals.ask(request("x"), Duration::from_millis(20)));
        assert_eq!(approvals.current(), None);
    }

    #[test]
    fn requests_are_shown_oldest_first_and_can_all_be_refused() {
        let approvals = Approvals::default();
        let first = approvals.clone();
        let second = approvals.clone();
        let one = thread::spawn(move || first.ask(request("first"), Duration::from_secs(10)));

        wait_for_pending(&approvals);

        let two = thread::spawn(move || second.ask(request("second"), Duration::from_secs(10)));

        while approvals
            .queue
            .lock()
            .map(|queue| queue.waiting.len())
            .unwrap_or(0)
            < 2
        {
            thread::yield_now();
        }

        assert_eq!(
            approvals.current().map(|pending| pending.request.title),
            Some("first".into())
        );

        approvals.refuse_all();

        assert!(!one.join().unwrap_or(true));
        assert!(!two.join().unwrap_or(true));
    }
}
