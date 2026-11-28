use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub(crate) const FAILURE_CEILING: u32 = 20;
pub(crate) const FAILURE_WINDOW: Duration = Duration::from_secs(10 * 60);

const TRACKED_CALLERS: usize = 10000;

pub(crate) type Now = Arc<dyn Fn() -> Instant + Send + Sync>;

#[derive(Clone, Copy)]
struct Tally {
    count: u32,
    since: Instant,
}

/// A key cannot be guessed; the ceiling only keeps a scanner from filling the site's logs through the gate.
pub(crate) struct Limiter {
    now: Now,
    callers: Mutex<HashMap<String, Tally>>,
}

impl Limiter {
    pub(crate) fn new(now: Now) -> Limiter {
        Limiter { now, callers: Mutex::new(HashMap::new()) }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Tally>> {
        self.callers.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn blocked(&self, ip: &str) -> bool {
        let callers = self.lock();

        self.current(&callers, ip).count >= FAILURE_CEILING
    }

    /// Records one refused key and says whether the caller is now over the ceiling.
    pub(crate) fn failed(&self, ip: &str) -> bool {
        let mut callers = self.lock();

        if callers.len() >= TRACKED_CALLERS {
            self.sweep(&mut callers);
        }

        let mut held = self.current(&callers, ip);
        held.count += 1;
        callers.insert(ip.to_string(), held);

        held.count > FAILURE_CEILING
    }

    fn current(&self, callers: &HashMap<String, Tally>, ip: &str) -> Tally {
        let now = (self.now)();

        match callers.get(ip) {
            Some(held) if now.saturating_duration_since(held.since) <= FAILURE_WINDOW => *held,
            _ => Tally { count: 0, since: now },
        }
    }

    fn sweep(&self, callers: &mut HashMap<String, Tally>) {
        let now = (self.now)();
        callers.retain(|_, held| now.saturating_duration_since(held.since) <= FAILURE_WINDOW);

        if callers.len() >= TRACKED_CALLERS {
            callers.clear();
        }
    }
}
