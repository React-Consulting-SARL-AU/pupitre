use std::time::{Duration, Instant};

pub const FLUSH_AFTER: Duration = Duration::from_millis(16);

/// Past this, the frame is cut short rather than let the buffer grow.
pub const FLUSH_ABOVE_BYTES: usize = 262_144;

pub type Delivery = Vec<(String, Vec<u8>)>;

/// A `docker build` writes hundreds of chunks a second: a burst reaches the screen once per frame.
pub struct TerminalBatch {
    wait: Duration,
    max_bytes: usize,
    chunks: Vec<(String, Vec<u8>)>,
    buffered: usize,
    deadline: Option<Instant>,
    sent_at: Option<Instant>,
}

impl Default for TerminalBatch {
    fn default() -> Self {
        Self::new(FLUSH_AFTER, FLUSH_ABOVE_BYTES)
    }
}

impl TerminalBatch {
    pub fn new(wait: Duration, max_bytes: usize) -> Self {
        Self {
            wait,
            max_bytes,
            chunks: Vec::new(),
            buffered: 0,
            deadline: None,
            sent_at: None,
        }
    }

    /// When the caller must call `flush`, if anything waits.
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    pub fn push(&mut self, id: &str, chunk: &[u8], now: Instant) -> Delivery {
        let since = self.sent_at.map(|sent| now.saturating_duration_since(sent));
        let quiet = since.is_none_or(|since| since >= self.wait);

        // A keystroke's echo arriving after a quiet frame would otherwise wait a whole frame for company.
        if self.deadline.is_none() && quiet {
            self.sent_at = Some(now);

            return vec![(id.to_owned(), chunk.to_vec())];
        }

        match self.chunks.iter_mut().find(|(held, _)| held == id) {
            Some((_, bytes)) => bytes.extend_from_slice(chunk),
            None => self.chunks.push((id.to_owned(), chunk.to_vec())),
        }

        self.buffered += chunk.len();

        if self.buffered >= self.max_bytes {
            return self.flush(now);
        }

        if self.deadline.is_none() {
            let elapsed = since.unwrap_or_default();

            self.deadline = Some(now + self.wait.saturating_sub(elapsed));
        }

        Vec::new()
    }

    pub fn flush(&mut self, now: Instant) -> Delivery {
        self.deadline = None;
        self.buffered = 0;
        self.sent_at = Some(now);

        std::mem::take(&mut self.chunks)
    }

    pub fn drop_session(&mut self, id: &str) {
        if let Some(index) = self.chunks.iter().position(|(held, _)| held == id) {
            let (_, bytes) = self.chunks.remove(index);

            self.buffered -= bytes.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: Duration = Duration::from_millis(5);

    fn sent(id: &str, data: &str) -> (String, Vec<u8>) {
        (id.to_owned(), data.as_bytes().to_vec())
    }

    #[test]
    fn sends_a_lone_echo_at_once_without_waiting_for_the_frame() {
        let mut batch = TerminalBatch::new(WAIT, FLUSH_ABOVE_BYTES);

        assert_eq!(batch.push("a", b"x", Instant::now()), [sent("a", "x")]);
        assert_eq!(batch.deadline(), None);
    }

    #[test]
    fn joins_what_follows_within_a_frame_into_one_send_per_session() {
        let mut batch = TerminalBatch::new(WAIT, FLUSH_ABOVE_BYTES);
        let start = Instant::now();

        assert_eq!(batch.push("a", b"first", start), [sent("a", "first")]);
        assert!(batch.push("a", b"hel", start).is_empty());
        assert!(batch.push("a", b"lo", start).is_empty());
        assert!(batch.push("b", b"other", start).is_empty());
        assert_eq!(batch.deadline(), Some(start + WAIT));
        assert_eq!(
            batch.flush(start + WAIT),
            [sent("a", "hello"), sent("b", "other")]
        );
    }

    #[test]
    fn sends_at_once_again_after_a_quiet_frame() {
        let mut batch = TerminalBatch::new(WAIT, FLUSH_ABOVE_BYTES);
        let start = Instant::now();

        batch.push("a", b"x", start);

        assert_eq!(batch.push("a", b"y", start + 4 * WAIT), [sent("a", "y")]);
    }

    #[test]
    fn cuts_the_frame_short_once_the_buffer_grows_past_its_ceiling() {
        let mut batch = TerminalBatch::new(Duration::from_millis(50), 10);
        let start = Instant::now();

        batch.push("a", b"x", start);

        assert_eq!(
            batch.push("a", b"0123456789", start),
            [sent("a", "0123456789")]
        );
        assert!(batch.push("a", b"y", start).is_empty());
    }

    #[test]
    fn forgets_a_dropped_session_without_sending_what_it_buffered() {
        let mut batch = TerminalBatch::new(WAIT, FLUSH_ABOVE_BYTES);
        let start = Instant::now();

        batch.push("a", b"x", start);
        batch.push("gone", b"never delivered", start);
        batch.drop_session("gone");

        assert!(batch.flush(start + WAIT).is_empty());
    }
}
