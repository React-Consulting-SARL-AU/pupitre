use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

/// `context.Context` reduced to what the agent uses: cancellation, inherited by children, awaited with a bound.
#[derive(Clone, Default)]
pub struct Context {
    state: Option<Arc<State>>,
}

#[derive(Default)]
struct State {
    done: Mutex<Inner>,
    signal: Condvar,
}

#[derive(Default)]
struct Inner {
    cancelled: bool,
    children: Vec<Weak<State>>,
}

impl State {
    fn cancel(&self) {
        let children = {
            let mut inner = self.done.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if inner.cancelled {
                return;
            }

            inner.cancelled = true;
            std::mem::take(&mut inner.children)
        };

        self.signal.notify_all();

        for child in children.iter().filter_map(Weak::upgrade) {
            child.cancel();
        }
    }
}

/// Cancels its context and every context derived from it.
#[derive(Clone)]
pub struct Cancel {
    state: Arc<State>,
}

impl Cancel {
    pub fn cancel(&self) {
        self.state.cancel();
    }
}

impl Context {
    /// `context.Background()`: never done.
    pub fn background() -> Context {
        Context::default()
    }

    pub fn with_cancel(&self) -> (Context, Cancel) {
        let state = Arc::new(State::default());

        if let Some(parent) = &self.state {
            let mut inner = parent.done.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

            if inner.cancelled {
                drop(inner);
                state.cancel();
            } else {
                inner.children.retain(|child| child.strong_count() > 0);
                inner.children.push(Arc::downgrade(&state));
            }
        }

        (Context { state: Some(state.clone()) }, Cancel { state })
    }

    pub fn is_done(&self) -> bool {
        self.state.as_ref().is_some_and(|state| state.done.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).cancelled)
    }

    /// Waits until done or until `timeout` passes; true when done.
    pub fn wait(&self, timeout: Duration) -> bool {
        let Some(state) = &self.state else {
            std::thread::sleep(timeout);
            return false;
        };

        let deadline = Instant::now() + timeout;
        let mut inner = state.done.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

        while !inner.cancelled {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }

            inner =
                state.signal.wait_timeout(inner, deadline - now).map(|(guard, _)| guard).unwrap_or_else(|poisoned| poisoned.into_inner().0);
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancel_reaches_every_child_and_wakes_a_waiter() {
        let (parent, cancel) = Context::background().with_cancel();
        let (child, _) = parent.with_cancel();

        let waiter = {
            let child = child.clone();
            std::thread::spawn(move || child.wait(Duration::from_secs(5)))
        };

        cancel.cancel();

        assert!(waiter.join().unwrap());
        assert!(parent.is_done() && child.is_done());
        assert!(!Context::background().is_done());
    }

    #[test]
    fn a_child_of_a_done_context_is_born_done() {
        let (parent, cancel) = Context::background().with_cancel();
        cancel.cancel();

        assert!(parent.with_cancel().0.is_done());
        assert!(!Context::background().wait(Duration::from_millis(1)));
    }
}
