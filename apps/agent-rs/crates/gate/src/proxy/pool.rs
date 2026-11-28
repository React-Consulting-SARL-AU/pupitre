use std::io::{self, BufReader};
use std::net::TcpStream;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// DefaultTransport's MaxIdleConns, MaxIdleConnsPerHost and IdleConnTimeout.
const MAX_IDLE: usize = 100;
const MAX_IDLE_PER_HOST: usize = 2;
const IDLE_TIMEOUT: Duration = Duration::from_secs(90);

/// A connection to an origin and what was read from it ahead.
pub(crate) struct Origin {
    pub(crate) stream: TcpStream,
    pub(crate) reader: BufReader<TcpStream>,
}

impl Origin {
    pub(crate) fn new(stream: TcpStream) -> io::Result<Origin> {
        let reader = BufReader::new(stream.try_clone()?);

        Ok(Origin { stream, reader })
    }

    /// An idle connection the origin closed, or wrote to unasked, is not worth a request.
    fn alive(&self) -> bool {
        if !self.reader.buffer().is_empty() || self.stream.set_nonblocking(true).is_err() {
            return false;
        }

        let alive = matches!(self.stream.peek(&mut [0u8; 1]), Err(error) if error.kind() == io::ErrorKind::WouldBlock);

        self.stream.set_nonblocking(false).is_ok() && alive
    }
}

struct Idle {
    upstream: String,
    origin: Origin,
    since: Instant,
}

/// The idle connections of DefaultTransport: the most recent is taken first, the oldest goes when the pool is full.
#[derive(Default)]
pub(crate) struct Transport {
    idle: Mutex<Vec<Idle>>,
}

impl Transport {
    fn lock(&self) -> MutexGuard<'_, Vec<Idle>> {
        self.idle.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn take(&self, upstream: &str) -> Option<Origin> {
        let mut idle = self.lock();
        expire(&mut idle);

        while let Some(at) = idle.iter().rposition(|held| held.upstream == upstream) {
            let held = idle.remove(at);
            if held.origin.alive() {
                return Some(held.origin);
            }
        }

        None
    }

    pub(crate) fn put(&self, upstream: &str, origin: Origin) {
        let mut idle = self.lock();
        expire(&mut idle);

        if idle.iter().filter(|held| held.upstream == upstream).count() >= MAX_IDLE_PER_HOST {
            return;
        }

        if idle.len() >= MAX_IDLE {
            idle.remove(0);
        }

        idle.push(Idle { upstream: upstream.to_string(), origin, since: Instant::now() });
    }

    /// Closes what has been idle past the timeout; serve runs it every second, as Go's timers would.
    pub(crate) fn sweep(&self) {
        expire(&mut self.lock());
    }

    #[cfg(test)]
    pub(crate) fn idle(&self) -> usize {
        self.lock().len()
    }
}

fn expire(idle: &mut Vec<Idle>) {
    idle.retain(|held| held.since.elapsed() < IDLE_TIMEOUT);
}
