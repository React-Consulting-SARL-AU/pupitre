use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerEvent {
    Suspend,
    /// The laptop woke: kept forwards are revived at once, as Electron's `powerMonitor` `resume` does.
    Resume,
}

/// Both clocks read in one place so a test can play a sleep.
pub trait Clocks {
    /// Stops while the machine sleeps (`Instant` on macOS and Linux).
    fn monotonic(&self) -> Duration;

    /// Keeps running through a sleep.
    fn wall(&self) -> Duration;
}

pub struct SystemClocks {
    origin: Instant,
}

impl Default for SystemClocks {
    fn default() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Clocks for SystemClocks {
    fn monotonic(&self) -> Duration {
        self.origin.elapsed()
    }

    fn wall(&self) -> Duration {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
    }
}

/// A gap this long between the wall clock and the monotonic one is a sleep; a clock set forward reads the same,
/// which only revives the kept forwards once more.
pub const SLEEP_GAP: Duration = Duration::from_secs(15);

pub const POLL_EVERY: Duration = Duration::from_secs(5);

/// Wake detection without a platform API: the monotonic clock does not count the time asleep, the wall clock does.
pub struct WakeDetector<C: Clocks> {
    clocks: C,
    monotonic: Duration,
    wall: Duration,
}

impl<C: Clocks> WakeDetector<C> {
    pub fn new(clocks: C) -> Self {
        let monotonic = clocks.monotonic();
        let wall = clocks.wall();

        Self {
            clocks,
            monotonic,
            wall,
        }
    }

    pub fn poll(&mut self) -> Option<PowerEvent> {
        let monotonic = self.clocks.monotonic();
        let wall = self.clocks.wall();
        let awake = monotonic.saturating_sub(self.monotonic);
        let passed = wall.saturating_sub(self.wall);

        self.monotonic = monotonic;
        self.wall = wall;

        (passed.saturating_sub(awake) >= SLEEP_GAP).then_some(PowerEvent::Resume)
    }
}

/// A running subscription; dropping it stops the watcher thread at its next poll.
pub struct PowerWatch {
    running: Arc<AtomicBool>,
}

impl PowerWatch {
    /// A source's watcher reads `running` and stops once it turns false.
    pub fn new(running: Arc<AtomicBool>) -> Self {
        Self { running }
    }
}

impl Drop for PowerWatch {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

/// Where power events come from; the app subscribes once at boot.
pub trait PowerEvents {
    fn subscribe(&self, on_event: Box<dyn Fn(PowerEvent) + Send>) -> Result<PowerWatch, String>;
}

/// The portable source: a thread compares the two clocks every `every`.
pub struct ClockWake<C: Clocks + Send + 'static> {
    pub clocks: fn() -> C,
    pub every: Duration,
}

impl Default for ClockWake<SystemClocks> {
    fn default() -> Self {
        Self {
            clocks: SystemClocks::default,
            every: POLL_EVERY,
        }
    }
}

impl<C: Clocks + Send + 'static> PowerEvents for ClockWake<C> {
    fn subscribe(&self, on_event: Box<dyn Fn(PowerEvent) + Send>) -> Result<PowerWatch, String> {
        let running = Arc::new(AtomicBool::new(true));
        let alive = Arc::clone(&running);
        let mut detector = WakeDetector::new((self.clocks)());
        let every = self.every;

        thread::Builder::new()
            .name("pupitre-wake".to_owned())
            .spawn(move || {
                while alive.load(Ordering::Relaxed) {
                    thread::sleep(every);

                    if let Some(event) = detector.poll() {
                        on_event(event);
                    }
                }
            })
            .map_err(|error| error.to_string())?;

        Ok(PowerWatch::new(running))
    }
}

/// logind's `PrepareForSleep(true)` before a suspend and `PrepareForSleep(false)` after it, on the system bus.
#[cfg(any(target_os = "linux", test))]
pub struct LogindPower;

#[cfg(any(target_os = "linux", test))]
impl PowerEvents for LogindPower {
    fn subscribe(&self, on_event: Box<dyn Fn(PowerEvent) + Send>) -> Result<PowerWatch, String> {
        let connection = zbus::blocking::Connection::system().map_err(|error| error.to_string())?;
        let manager = zbus::blocking::Proxy::new(
            &connection,
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )
        .map_err(|error| error.to_string())?;
        let signals = manager
            .receive_signal("PrepareForSleep")
            .map_err(|error| error.to_string())?;
        let running = Arc::new(AtomicBool::new(true));
        let alive = Arc::clone(&running);

        thread::Builder::new()
            .name("pupitre-logind".to_owned())
            .spawn(move || {
                let _connection = connection;

                for signal in signals {
                    if !alive.load(Ordering::Relaxed) {
                        break;
                    }

                    if let Ok(starting) = signal.body().deserialize::<bool>() {
                        on_event(if starting {
                            PowerEvent::Suspend
                        } else {
                            PowerEvent::Resume
                        });
                    }
                }
            })
            .map_err(|error| error.to_string())?;

        Ok(PowerWatch::new(running))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Mutex;
    use std::sync::mpsc::channel;

    use super::*;

    #[derive(Clone, Default)]
    struct Played {
        monotonic: Rc<Cell<u64>>,
        wall: Rc<Cell<u64>>,
    }

    impl Played {
        fn awake(&self, seconds: u64) {
            self.monotonic.set(self.monotonic.get() + seconds);
            self.wall.set(self.wall.get() + seconds);
        }

        fn asleep(&self, seconds: u64) {
            self.wall.set(self.wall.get() + seconds);
        }
    }

    impl Clocks for Played {
        fn monotonic(&self) -> Duration {
            Duration::from_secs(self.monotonic.get())
        }

        fn wall(&self) -> Duration {
            Duration::from_secs(1_800_000_000 + self.wall.get())
        }
    }

    #[test]
    fn a_sleep_is_seen_once_on_the_next_poll() {
        let played = Played::default();
        let mut detector = WakeDetector::new(played.clone());

        played.awake(5);
        assert_eq!(detector.poll(), None);

        played.asleep(3600);
        played.awake(5);
        assert_eq!(detector.poll(), Some(PowerEvent::Resume));

        played.awake(5);
        assert_eq!(detector.poll(), None);
    }

    #[test]
    fn a_short_stall_or_a_clock_set_back_is_not_a_sleep() {
        let played = Played::default();
        let mut detector = WakeDetector::new(played.clone());

        played.asleep(10);
        assert_eq!(detector.poll(), None);

        played.wall.set(0);
        played.awake(5);
        assert_eq!(detector.poll(), None);
    }

    struct Jumped {
        calls: Mutex<u64>,
    }

    impl Clocks for Jumped {
        fn monotonic(&self) -> Duration {
            Duration::ZERO
        }

        fn wall(&self) -> Duration {
            let mut calls = self
                .calls
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *calls += 1;

            Duration::from_secs(*calls * 3600)
        }
    }

    #[test]
    fn logind_is_a_power_source_like_the_others() {
        fn source(_: &dyn PowerEvents) {}

        source(&LogindPower);
        source(&ClockWake::default());
    }

    #[test]
    fn a_subscription_calls_back_and_stops_when_dropped() {
        let source = ClockWake {
            clocks: || Jumped {
                calls: Mutex::new(0),
            },
            every: Duration::from_millis(5),
        };
        let (sent, received) = channel();

        let watch = source
            .subscribe(Box::new(move |event| {
                let _ = sent.send(event);
            }))
            .expect("subscribe");

        assert_eq!(
            received.recv_timeout(Duration::from_secs(5)),
            Ok(PowerEvent::Resume)
        );

        drop(watch);
    }
}
