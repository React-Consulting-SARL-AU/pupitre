use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use contract::{AgentStateKey, BackupBeat, BackupDeclaration, KeysBeat};
use gocompat::context::Context;
use gocompat::json::{is_zero, nullable};
use gocompat::sprintf;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::error::{Cause, Error, Failure};
use crate::transport::{Call, Outcome, perform};
use crate::{DEFAULT_BASE_URL, DEFAULT_CONTROL_TIMEOUT, DEFAULT_MAX_BYTES, DEFAULT_TIMEOUT, proxy, url};

/// How often a call in flight looks at its context: the transport itself cannot be interrupted.
const CANCEL_POLL: Duration = Duration::from_millis(20);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Client {
    pub base_url: String,
    pub token: String,
    pub version: String,
    /// Zero keeps DEFAULT_MAX_BYTES.
    pub max_bytes: u64,
    /// Zero keeps DEFAULT_CONTROL_TIMEOUT.
    pub control_timeout: Duration,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    #[serde(deserialize_with = "nullable")]
    pub license: String,
    #[serde(with = "gocompat::time::json")]
    pub valid_until: OffsetDateTime,
    /// None when the platform predates approvals: the keys are then left alone.
    pub keys: Option<Vec<AgentStateKey>>,
    #[serde(deserialize_with = "nullable")]
    pub target_version: String,
    #[serde(deserialize_with = "nullable")]
    pub minimum_version: String,
    #[serde(deserialize_with = "nullable")]
    pub hostname: String,
    #[serde(deserialize_with = "nullable")]
    pub server_id: String,
}

impl Default for State {
    fn default() -> State {
        State {
            license: String::new(),
            valid_until: gocompat::time::ZERO,
            keys: None,
            target_version: String::new(),
            minimum_version: String::new(),
            hostname: String::new(),
            server_id: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Enrollment {
    #[serde(rename = "enrollment_token")]
    pub token: String,
    pub host_public_key: String,
    pub agent_version: String,
    pub arch: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Heartbeat {
    pub disk: f64,
    pub ram: f64,
    pub load: f64,
    pub sessions: Vec<String>,
    pub stack_version: String,
    pub modules: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub agent_version: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub ssh_user: String,
    /// Omitted when unmeasured, so the platform keeps null rather than recording a machine with no disk.
    #[serde(skip_serializing_if = "is_zero")]
    pub disk_total_gb: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub disk_free_gb: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub ram_total_mb: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub ram_used_mb: f64,
    /// Omitted without the backup module, so the platform keeps what it knew.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<BackupBeat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<KeysBeat>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReleaseInfo {
    #[serde(deserialize_with = "nullable")]
    pub version: String,
    #[serde(deserialize_with = "nullable")]
    pub arch: String,
    #[serde(deserialize_with = "nullable")]
    pub sha256: String,
    #[serde(deserialize_with = "nullable")]
    pub signature: String,
    #[serde(deserialize_with = "nullable")]
    pub channel: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ExchangeAnswer {
    #[serde(deserialize_with = "nullable")]
    server_token: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
    #[serde(deserialize_with = "nullable")]
    error: RefusalDetail,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusalDetail {
    #[serde(deserialize_with = "nullable")]
    code: String,
    #[serde(deserialize_with = "nullable")]
    message: String,
}

const GET: &str = "GET";
const POST: &str = "POST";
const DELETE: &str = "DELETE";

impl Client {
    pub fn release(&self, ctx: &Context, version: &str) -> Result<Vec<u8>, Error> {
        self.call(ctx, GET, &format!("/agent/release/{}", url::path_escape(version)), None, true, DEFAULT_TIMEOUT)
    }

    pub fn release_metadata(&self, ctx: &Context, version: &str) -> Result<ReleaseInfo, Error> {
        let path = format!("/agent/release/{}/metadata", url::path_escape(version));

        let raw = self.get(ctx, &path)?;

        let info: ReleaseInfo = gocompat::json::unmarshal(&raw).map_err(|_| Error::caused(&path, Cause::UnreadableAnswer))?;
        if info.sha256.is_empty() || info.signature.is_empty() {
            return Err(Error::caused(&path, Cause::IncompleteAnswer("without hash or signature")));
        }

        Ok(info)
    }

    pub fn state(&self, ctx: &Context) -> Result<State, Error> {
        let raw = self.get(ctx, "/agent/state")?;

        gocompat::json::unmarshal(&raw).map_err(|_| Error::caused("/agent/state", Cause::UnreadableAnswer))
    }

    pub fn exchange(&self, ctx: &Context, enrollment: &Enrollment) -> Result<String, Error> {
        let body = gocompat::json::marshal(enrollment);

        let raw = self.call(ctx, POST, "/agent/exchange", Some(body), false, self.control())?;

        match gocompat::json::unmarshal::<ExchangeAnswer>(&raw) {
            Ok(answer) if !answer.server_token.is_empty() => Ok(answer.server_token),
            _ => Err(Error::caused("/agent/exchange", Cause::IncompleteAnswer("without a server token"))),
        }
    }

    pub fn beat(&self, ctx: &Context, beat: &Heartbeat) -> Result<(), Error> {
        let body = gocompat::json::marshal(beat);

        self.call(ctx, POST, "/agent/heartbeat", Some(body), true, self.control()).map(|_| ())
    }

    /// Declaring the same backup twice is not an error.
    pub fn declare_backup(&self, ctx: &Context, declaration: &BackupDeclaration) -> Result<(), Error> {
        let body = gocompat::json::marshal(declaration);

        self.call(ctx, POST, "/agent/backups", Some(body), true, self.control()).map(|_| ())
    }

    pub fn forget_backup(&self, ctx: &Context, id: &str) -> Result<(), Error> {
        let path = format!("/agent/backups/{}", url::path_escape(id));

        match self.call(ctx, DELETE, &path, None, true, self.control()) {
            Err(failure) if failure.not_found() => Ok(()),
            other => other.map(|_| ()),
        }
    }

    fn get(&self, ctx: &Context, path: &str) -> Result<Vec<u8>, Error> {
        self.call(ctx, GET, path, None, true, self.control())
    }

    fn call(
        &self,
        ctx: &Context,
        method: &'static str,
        path: &str,
        body: Option<Vec<u8>>,
        authenticated: bool,
        timeout: Duration,
    ) -> Result<Vec<u8>, Error> {
        let base = self.base().map_err(|text| Error::caused(path, Cause::Address(text)))?;

        if authenticated && self.token.is_empty() {
            return Err(Error::caused(path, Cause::NoToken));
        }

        let target = format!("{}{path}", base.url);
        let unsent = |failure: Failure| Error::caused(path, Cause::Request { op: operation(method), url: target.clone(), failure });

        let port = match base.port.as_str() {
            "" if base.scheme == "https" => "443",
            "" => "80",
            port => port,
        };

        let mut headers = Vec::with_capacity(4);
        if authenticated {
            headers.push(("Authorization", format!("Bearer {}", self.token)));
        }
        if body.is_some() {
            headers.push(("Content-Type", "application/json".to_string()));
        }
        headers.push(("Accept", "*/*".to_string()));
        headers.push(("User-Agent", self.user_agent()));

        let call = Call {
            method,
            url: target.clone(),
            hostname: base.hostname.clone(),
            address: format!("{}:{port}", base.hostname),
            headers,
            body,
            timeout,
            proxy: proxy::proxy_for(&base.scheme, &base.hostname, &base.port, |name| std::env::var(name).unwrap_or_default()),
            limit: self.max_bytes(),
        };

        match run(ctx, call) {
            Outcome::Answer(answer) => Ok(answer),
            Outcome::Refused { status, detail } => Err(refusal(&base.url, path, status, &detail)),
            Outcome::Oversized => Err(Error::caused(path, Cause::OversizedAnswer(self.max_bytes() as i64))),
            Outcome::Unsent(failure) => Err(unsent(failure)),
            Outcome::Broken(failure) => Err(Error::caused(path, Cause::Body(failure))),
        }
    }

    fn user_agent(&self) -> String {
        if self.version.is_empty() {
            return "pupitred".to_string();
        }

        format!("pupitred/{}", self.version)
    }

    fn control(&self) -> Duration {
        if self.control_timeout.is_zero() { DEFAULT_CONTROL_TIMEOUT } else { self.control_timeout }
    }

    fn max_bytes(&self) -> u64 {
        if self.max_bytes == 0 { DEFAULT_MAX_BYTES } else { self.max_bytes }
    }

    /// Plaintext is tolerated on the loopback only, where the tests run their fake platform.
    fn base(&self) -> Result<Base, String> {
        let raw = self.base_url.strip_suffix('/').unwrap_or(&self.base_url);
        let raw = if raw.is_empty() { DEFAULT_BASE_URL } else { raw };

        let Some(address) = url::parse(raw) else {
            return Err(sprintf!("unreadable platform address: %s", raw));
        };

        if address.scheme != "https" && !loopback(address.hostname()) {
            return Err(sprintf!("plaintext platform address: %s", raw));
        }

        Ok(Base {
            url: raw.to_string(),
            hostname: address.hostname().to_string(),
            port: address.port().to_string(),
            scheme: address.scheme,
        })
    }
}

struct Base {
    url: String,
    scheme: String,
    hostname: String,
    port: String,
}

fn run(ctx: &Context, call: Call) -> Outcome {
    let timeout = call.timeout;

    bounded(ctx, timeout, move |answered| perform(call, answered))
}

/// On its own thread, so a cancelled context or Go's Client.Timeout ends the wait even before ureq's timers start.
fn bounded(ctx: &Context, timeout: Duration, work: impl FnOnce(&AtomicBool) -> Outcome + Send + 'static) -> Outcome {
    if ctx.is_done() {
        return Outcome::Unsent(Failure::Canceled);
    }

    let deadline = Instant::now() + timeout;
    let answered = Arc::new(AtomicBool::new(false));

    let (sender, receiver) = mpsc::channel();
    {
        let answered = answered.clone();
        std::thread::spawn(move || sender.send(work(&answered)));
    }

    loop {
        let left = deadline.saturating_duration_since(Instant::now());

        match receiver.recv_timeout(left.min(CANCEL_POLL)) {
            Ok(outcome) => return outcome,
            Err(mpsc::RecvTimeoutError::Timeout) if ctx.is_done() => return Outcome::Unsent(Failure::Canceled),
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() >= deadline => return expired(&answered),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Outcome::Unsent(Failure::Other("transport thread lost".to_string())),
        }
    }
}

fn expired(answered: &AtomicBool) -> Outcome {
    if answered.load(Ordering::SeqCst) {
        return Outcome::Broken(Failure::Timeout { reading_body: true });
    }

    Outcome::Unsent(Failure::Timeout { reading_body: false })
}

/// Keeping the code is what tells a revoked token apart from a network that flinched.
fn refusal(base: &str, path: &str, status: u16, detail: &[u8]) -> Error {
    let mut failure = Error { path: path.to_string(), status, base: base.to_string(), ..Error::default() };

    if let Ok(body) = gocompat::json::unmarshal::<Refusal>(detail) {
        failure.code = body.error.code;
        failure.message = body.error.message;
    }

    failure
}

/// url.Error's Op: the method with only its first letter in capitals.
fn operation(method: &str) -> String {
    let mut letters = method.chars();

    letters.next().map(|first| format!("{first}{}", letters.as_str().to_lowercase())).unwrap_or_default()
}

fn loopback(host: &str) -> bool {
    host == "localhost" || host.parse::<IpAddr>().is_ok_and(|address| address.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMEOUT: Duration = Duration::from_millis(40);

    fn stalled(answer: bool) -> impl FnOnce(&AtomicBool) -> Outcome + Send + 'static {
        move |answered| {
            answered.store(answer, Ordering::SeqCst);
            std::thread::sleep(Duration::from_secs(30));

            Outcome::Answer(Vec::new())
        }
    }

    #[test]
    fn a_transport_stalled_before_its_own_timers_is_cut_at_the_deadline() {
        let started = Instant::now();
        let outcome = bounded(&Context::background(), TIMEOUT, stalled(false));

        assert!(matches!(outcome, Outcome::Unsent(Failure::Timeout { reading_body: false })));
        assert!(started.elapsed() >= TIMEOUT, "cut before the deadline: {:?}", started.elapsed());
        assert!(started.elapsed() < TIMEOUT * 25, "held past the deadline: {:?}", started.elapsed());
    }

    #[test]
    fn a_deadline_met_after_the_headers_reads_as_a_body_timeout() {
        let outcome = bounded(&Context::background(), TIMEOUT, stalled(true));

        assert!(matches!(outcome, Outcome::Broken(Failure::Timeout { reading_body: true })));
    }
}
