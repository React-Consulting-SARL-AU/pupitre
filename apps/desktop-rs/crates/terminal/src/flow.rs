use std::time::{Duration, Instant};

/// Output closer than this belongs to one stream.
const GAP: Duration = Duration::from_millis(200);
/// A stream is weighed once per window.
const WINDOW: Duration = Duration::from_secs(1);
/// Below this a stream is held back by the link, and tmux had better pause the pane than queue behind it.
const SLOW_LINK: f64 = 2_000_000.;
/// Above this the link keeps up, and tmux's own throttling answers a Ctrl-C sooner than a pause and recapture.
const FAST_LINK: f64 = 4_000_000.;

/// tmux's `pause-after` trades its own throttling for pauses: measured on an 80 ms link, it took a Ctrl-C's
/// answer during `yes` from 2.5–5.5 s to 0.4–1.4 s at 8 Mbit/s, but from 0.1 s to 0.3–1.2 s at full speed.
/// So it is turned on only while a stream shows the link to be slow.
#[derive(Debug, Default)]
pub struct Flow {
    since: Option<Instant>,
    last: Option<Instant>,
    bytes: usize,
    pausing: bool,
}

impl Flow {
    /// `Some(true)` when `pause-after` should go on, `Some(false)` when off.
    pub fn note(&mut self, bytes: usize, now: Instant) -> Option<bool> {
        let streaming = self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < GAP);

        if !streaming {
            self.since = Some(now);
            self.bytes = 0;
        }

        self.last = Some(now);
        self.bytes += bytes;

        let since = self.since?;
        let elapsed = now.saturating_duration_since(since);

        if elapsed < WINDOW {
            return None;
        }

        let rate = self.bytes as f64 / elapsed.as_secs_f64();

        self.since = Some(now);
        self.bytes = 0;

        if !self.pausing && rate < SLOW_LINK {
            self.pausing = true;

            return Some(true);
        }

        if self.pausing && rate >= FAST_LINK {
            self.pausing = false;

            return Some(false);
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stream of `per_second` bytes for `seconds`, in 50 ms chunks; what the flow asked for along the way.
    fn stream(flow: &mut Flow, start: Instant, per_second: usize, seconds: u64) -> Vec<bool> {
        let chunks = seconds * 20;

        (0..chunks)
            .filter_map(|index| {
                flow.note(per_second / 20, start + Duration::from_millis(50 * index))
            })
            .collect()
    }

    #[test]
    fn a_slow_stream_turns_pausing_on_once_and_a_fast_one_off() {
        let mut flow = Flow::default();
        let start = Instant::now();

        assert_eq!(stream(&mut flow, start, 800_000, 3), [true]);
        assert_eq!(
            stream(&mut flow, start + Duration::from_secs(3), 9_000_000, 3),
            [false]
        );
    }

    #[test]
    fn a_fast_link_never_pauses_and_short_bursts_are_not_weighed() {
        let mut flow = Flow::default();
        let start = Instant::now();

        assert!(stream(&mut flow, start, 9_000_000, 4).is_empty());

        for burst in 0..10 {
            let at = start + Duration::from_secs(10 + burst);

            assert_eq!(flow.note(100, at), None);
        }
    }
}
