use std::sync::Mutex;

use sys::{Context, file};
use time::Duration;

use crate::Sleep;

const STAT_PATH: &str = "/proc/stat";

/// Ticks of /proc/stat in a second, fixed by the kernel's user interface on both architectures.
const TICKS: u64 = 100;

/// Under this many ticks per core the share is noise: a second reader gets the last answer and moves nothing.
const MIN_TICKS: u64 = TICKS;

/// What the first snapshot of a session waits to have two readings to compare.
const FIRST_SAMPLE: Duration = Duration::milliseconds(200);

/// user nice system idle iowait irq softirq steal: guest time is already counted in user.
const FIELDS: usize = 8;
const IDLE: usize = 3;
const IOWAIT: usize = 4;

#[derive(Clone, Debug, PartialEq)]
struct Counters {
    cores: u64,
    ticks: [u64; FIELDS],
}

impl Counters {
    fn read(ctx: &dyn Context) -> Option<Counters> {
        let raw = file::read(ctx, STAT_PATH).ok()?;
        let text = String::from_utf8_lossy(&raw);
        let mut ticks = [0; FIELDS];
        let mut fields = text.lines().find_map(|line| line.strip_prefix("cpu "))?.split_whitespace();

        for (at, tick) in ticks.iter_mut().enumerate() {
            *tick = match fields.next() {
                Some(field) => field.parse().ok()?,
                None if at > IDLE => 0,
                None => return None,
            };
        }

        let cores = text.lines().filter(|line| line.starts_with("cpu") && !line.starts_with("cpu ")).count() as u64;

        Some(Counters { cores: cores.max(1), ticks })
    }

    /// Per field, as iowait may step back on its own; steal counts as work, the machine had some and waited to run it.
    fn since(&self, before: &Counters) -> Spent {
        let mut spent = Spent { total: 0, idle: 0 };

        for at in 0..FIELDS {
            let ticks = self.ticks[at].saturating_sub(before.ticks[at]);
            spent.total += ticks;

            if at == IDLE || at == IOWAIT {
                spent.idle += ticks;
            }
        }

        spent
    }
}

struct Spent {
    total: u64,
    idle: u64,
}

impl Spent {
    fn percent(&self) -> Option<f64> {
        (self.total > 0).then(|| ((self.total - self.idle) as f64 / self.total as f64 * 1000.0).round() / 10.0)
    }
}

struct Sample {
    counters: Counters,
    percent: Option<f64>,
}

/// The processors' share of work between two snapshots of one session, each session holding its own.
#[derive(Default)]
pub(crate) struct Meter(Mutex<Option<Sample>>);

impl Meter {
    pub(crate) fn read(&self, ctx: &dyn Context, sleep: &Sleep) -> Option<f64> {
        let mut held = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

        let Some(last) = held.as_ref() else {
            let before = Counters::read(ctx)?;
            sleep(FIRST_SAMPLE);
            let counters = Counters::read(ctx)?;
            let percent = counters.since(&before).percent();

            *held = Some(Sample { counters, percent });
            return percent;
        };

        let counters = Counters::read(ctx)?;
        let spent = counters.since(&last.counters);

        if spent.total < MIN_TICKS * counters.cores && counters.ticks[IDLE] >= last.counters.ticks[IDLE] {
            return last.percent;
        }

        let percent = spent.percent();
        *held = Some(Sample { counters, percent });

        percent
    }
}
