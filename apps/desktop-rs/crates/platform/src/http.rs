use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::{Duration, Instant};

use ureq::Agent;
use ureq::http::{HeaderMap, Request};
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};

/// How soon a stop is noticed while a call is in flight.
const SLICE: Duration = Duration::from_millis(50);

/// Far above any answer the platform or a provider sends; only the agent download goes higher.
pub(crate) const ANSWER_LIMIT: u64 = 10 * 1024 * 1024;

static CLOSING: AtomicBool = AtomicBool::new(false);

// A tenth of a second on an idle Mac, seconds under load: read once, inside the first bounded call.
static ROOTS: LazyLock<Arc<Vec<Certificate<'static>>>> = LazyLock::new(|| {
    Arc::new(
        rustls_native_certs::load_native_certs()
            .certs
            .iter()
            .map(|der| Certificate::from_der(der).to_owned())
            .collect(),
    )
});

/// For the app's quit: every call in flight returns at once, and none starts after.
pub fn close_all() {
    CLOSING.store(true, Ordering::SeqCst);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unanswered {
    Failed(String),
    TimedOut(Duration),
    Stopped,
}

impl Unanswered {
    pub(crate) fn reason(&self) -> String {
        match self {
            Self::Failed(reason) => reason.clone(),
            Self::TimedOut(limit) => format!("timeout: no answer within {} s", limit.as_secs()),
            Self::Stopped => "the call was stopped".to_owned(),
        }
    }
}

pub(crate) struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Answer {
    pub(crate) fn header(&self, name: &str) -> Option<String> {
        self.headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    }

    pub(crate) fn json(&self) -> Option<serde_json::Value> {
        serde_json::from_slice(&self.body).ok()
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// TLS 1.2 and 1.3 only, verified against the system's roots; redirects are read, never followed.
fn agent(timeout: Duration) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::Specific(ROOTS.clone()))
        .unversioned_rustls_crypto_provider(Arc::new(rustls_graviola::default_provider()))
        .build();

    Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(timeout))
        .build()
        .new_agent()
}

/// ureq's timers start only once its agent is built; the deadline here starts when the call does.
#[derive(Clone)]
pub(crate) struct Http {
    agent: Arc<OnceLock<Agent>>,
    timeout: Duration,
    limit: u64,
}

impl Http {
    pub(crate) fn new(timeout: Duration, limit: u64) -> Self {
        Self {
            agent: Arc::new(OnceLock::new()),
            timeout,
            limit,
        }
    }

    /// The whole call, body included, within the timeout; `stop` abandons it early.
    pub(crate) fn exchange(
        &self,
        request: Request<Vec<u8>>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Answer, Unanswered> {
        let (agent, timeout, limit) = (self.agent.clone(), self.timeout, self.limit);
        let failed = |error: ureq::Error| Unanswered::Failed(error.to_string());

        bounded(self.timeout, stop, move || {
            let mut response = agent
                .get_or_init(|| self::agent(timeout))
                .run(request)
                .map_err(failed)?;
            let body = response
                .body_mut()
                .with_config()
                .limit(limit)
                .read_to_vec()
                .map_err(failed)?;

            Ok(Answer {
                status: response.status().as_u16(),
                headers: response.headers().clone(),
                body,
            })
        })
    }
}

pub(crate) fn never() -> bool {
    false
}

/// A call left behind ends on ureq's own timeout; nobody waits for it.
pub(crate) fn bounded<T: Send + 'static>(
    limit: Duration,
    stop: &dyn Fn() -> bool,
    work: impl FnOnce() -> Result<T, Unanswered> + Send + 'static,
) -> Result<T, Unanswered> {
    let deadline = Instant::now() + limit;
    let stopped = || CLOSING.load(Ordering::SeqCst) || stop();

    if stopped() {
        return Err(Unanswered::Stopped);
    }

    let (sender, answer) = sync_channel(1);

    std::thread::Builder::new()
        .name("pupitre-http".to_owned())
        .spawn(move || {
            let _ = sender.send(work());
        })
        .map_err(|error| Unanswered::Failed(error.to_string()))?;

    loop {
        let left = deadline.saturating_duration_since(Instant::now());

        if left.is_zero() {
            return Err(Unanswered::TimedOut(limit));
        }

        match answer.recv_timeout(left.min(SLICE)) {
            Ok(done) => return done,
            Err(RecvTimeoutError::Timeout) if stopped() => return Err(Unanswered::Stopped),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Unanswered::Failed(
                    "the call ended without an answer".to_owned(),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    const STALL: Duration = Duration::from_secs(3);
    const LIMIT: Duration = Duration::from_millis(200);

    #[test]
    fn a_call_that_stalls_before_its_transport_starts_its_timers_still_ends_on_time() {
        let started = Instant::now();
        let answer = bounded(LIMIT, &never, || {
            std::thread::sleep(STALL);

            Ok(())
        });

        assert_eq!(answer, Err(Unanswered::TimedOut(LIMIT)));
        assert!(started.elapsed() < LIMIT * 3);
    }

    #[test]
    fn a_stop_abandons_the_call_in_flight() {
        let polled = Arc::new(AtomicUsize::new(0));
        let counted = polled.clone();
        let stop = move || counted.fetch_add(1, Ordering::SeqCst) >= 2;
        let started = Instant::now();
        let answer = bounded(STALL, &stop, || {
            std::thread::sleep(STALL);

            Ok(())
        });

        assert_eq!(answer, Err(Unanswered::Stopped));
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(polled.load(Ordering::SeqCst) >= 3);
    }

    #[test]
    fn an_answer_in_time_is_handed_back() {
        assert_eq!(bounded(LIMIT, &never, || Ok(7)), Ok(7));
        assert_eq!(
            bounded(LIMIT, &|| true, || Ok(7)),
            Err(Unanswered::Stopped)
        );
    }
}
