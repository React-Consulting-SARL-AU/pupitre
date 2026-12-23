use std::collections::HashSet;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use async_io::Timer;
use contract::commands::checked_result;
use contract::{Event, HelloParams, HelloResult, Incoming, PROTOCOL_VERSION, Request};
use futures::channel::oneshot;
use futures::future::{Either, select};
use futures::lock::Mutex as Turn;
use serde_json::Value;

use crate::client::{Call, ChannelState, ClientOptions};
use crate::error::{CallError, Refusal};
use crate::launch::{Launcher, Purpose, SUDO_PROMPT, Spawned};
use crate::resume::{RESUMABLE, finished, replay_steps, report_of_run, step_key};
use crate::routing::{call_timeout, timeout_of};

/// No envelope comes near this; a remote that is not the agent could, and the app must not swell with it.
pub(crate) const LINE_LIMIT: usize = 4 * 1024 * 1024;

const STDERR_KEPT: usize = 2000;

const HEARD_POLL: Duration = Duration::from_millis(25);

pub type EventSink = Box<dyn FnMut(Event) + Send>;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Pending {
    id: u64,
    on_event: Option<EventSink>,
    done: oneshot::Sender<Result<Value, CallError>>,
}

struct Session {
    stdin: Mutex<Box<dyn Write + Send>>,
    kill: Mutex<Box<dyn FnMut() + Send>>,
    pending: Mutex<Option<Pending>>,
    alive: AtomicBool,
    heard: AtomicBool,
    announced: AtomicBool,
    stderr: Mutex<String>,
    greeting: Mutex<Option<HelloResult>>,
    prompts: Mutex<Prompts>,
    sudo_refused: AtomicBool,
}

struct Outgoing<'a> {
    cmd: &'a str,
    params: Option<Value>,
    secrets: Option<Value>,
    on_event: Option<EventSink>,
}

/// `tail` catches a sudo prompt split across two chunks.
#[derive(Default)]
struct Prompts {
    seen: usize,
    tail: String,
}

impl Prompts {
    fn hear(&mut self, chunk: &str) -> usize {
        let heard = format!("{}{chunk}", self.tail);
        let keep = SUDO_PROMPT.len() - 1;
        let cut = (heard.len().saturating_sub(keep)..=heard.len())
            .find(|at| heard.is_char_boundary(*at))
            .unwrap_or(heard.len());

        self.seen += heard.matches(SUDO_PROMPT).count();
        self.tail = heard[cut..].to_owned();

        self.seen
    }
}

impl Session {
    fn settle(&self, outcome: Result<Value, CallError>) {
        if let Some(pending) = locked(&self.pending).take() {
            let _ = pending.done.send(outcome);
        }
    }

    fn settle_if(&self, id: u64, outcome: Result<Value, CallError>) -> bool {
        let mut pending = locked(&self.pending);

        if pending.as_ref().is_some_and(|held| held.id == id) {
            if let Some(held) = pending.take() {
                let _ = held.done.send(outcome);
            }

            return true;
        }

        false
    }

    fn sever(&self) {
        self.alive.store(false, Ordering::SeqCst);
        (locked(&self.kill))();
    }

    fn last_complaint(&self) -> String {
        locked(&self.stderr)
            .lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty())
            .unwrap_or_default()
            .to_owned()
    }

    fn take(&self, line: &str) {
        let Some(incoming) = Incoming::parse(line) else {
            return;
        };

        let id = incoming.id();

        match incoming {
            Incoming::Event(event) => {
                let mut pending = locked(&self.pending);

                if let Some(held) = pending.as_mut().filter(|held| held.id == id)
                    && let Some(on_event) = held.on_event.as_mut()
                {
                    on_event(event);
                }
            }
            // Another id belongs to an abandoned command: taking it would answer the next one with its result.
            Incoming::Answer { result, .. } => {
                self.settle_if(id, Ok(result));
            }
            Incoming::Refusal { error, .. } => {
                self.settle_if(id, Err(CallError::Agent(Box::new(error))));
            }
        }
    }
}

struct State {
    session: Option<Arc<Session>>,
    next_id: u64,
    failures: u32,
    refusal: Option<CallError>,
}

/// `id` keeps growing across reconnections so a late answer from a previous session is never taken for this one.
pub(crate) struct Channel {
    server: String,
    purpose: Purpose,
    launcher: Arc<dyn Launcher>,
    options: Arc<ClientOptions>,
    turn: Turn<()>,
    state: Mutex<State>,
    waiting: AtomicUsize,
    /// Bumped by every call, so a rest scheduled before one never cuts it.
    activity: AtomicU64,
}

/// Cuts the session when the caller walks away mid-command: the agent writes until done, for nobody.
struct Abandon {
    session: Arc<Session>,
    id: u64,
    armed: bool,
}

impl Drop for Abandon {
    fn drop(&mut self) {
        if self.armed
            && self
                .session
                .settle_if(self.id, Err(CallError::from(Refusal::Closed)))
        {
            self.session.sever();
        }
    }
}

impl Channel {
    pub(crate) fn new(
        server: &str,
        purpose: Purpose,
        launcher: Arc<dyn Launcher>,
        options: Arc<ClientOptions>,
    ) -> Self {
        Self {
            server: server.to_owned(),
            purpose,
            launcher,
            options,
            turn: Turn::new(()),
            state: Mutex::new(State {
                session: None,
                next_id: 1,
                failures: 0,
                refusal: None,
            }),
            waiting: AtomicUsize::new(0),
            activity: AtomicU64::new(0),
        }
    }

    pub(crate) fn ahead(&self) -> usize {
        self.waiting.load(Ordering::SeqCst)
    }

    pub(crate) fn greeting(&self) -> Option<HelloResult> {
        let session = locked(&self.state).session.clone()?;

        if !session.alive.load(Ordering::SeqCst) {
            return None;
        }

        locked(&session.greeting).clone()
    }

    /// The refusal stays so nothing reopens a channel the app closed.
    pub(crate) fn close(&self) {
        let session = {
            let mut state = locked(&self.state);

            state.refusal = Some(Refusal::Closed.into());
            state.session.take()
        };

        if let Some(session) = session {
            session.settle(Err(Refusal::Closed.into()));
            session.announced.store(false, Ordering::SeqCst);
            session.sever();
        }
    }

    pub(crate) async fn run(
        self: &Arc<Self>,
        cmd: &str,
        params: Option<Value>,
        call: Call,
    ) -> Result<Value, CallError> {
        let ahead = self.waiting.fetch_add(1, Ordering::SeqCst);
        self.activity.fetch_add(1, Ordering::SeqCst);

        if ahead > 0
            && let Some(on_queued) = call.on_queued
        {
            log::debug!(
                "agent {} {} queued {cmd}",
                self.server,
                self.purpose.as_str()
            );
            on_queued();
        }

        let outcome = self
            .exchange(cmd, params, call.secrets, call.on_event, call.timeout)
            .await
            .and_then(|result| self.weigh(cmd, result));

        if self.waiting.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.rest_later();
        }

        outcome
    }

    /// A result off the contract is logged; one bound for a command line or a path is refused.
    fn weigh(&self, cmd: &str, result: Value) -> Result<Value, CallError> {
        let enforced = self.options.enforced_results.contains(cmd);

        if !(enforced || self.options.validate_results) {
            return Ok(result);
        }

        match checked_result(cmd, result.clone()) {
            Some(Err(error)) => {
                log::warn!(
                    "agent {} {cmd} answered off the contract: {error}",
                    self.server
                );

                if enforced {
                    return Err(CallError::Shape {
                        cmd: cmd.to_owned(),
                        detail: error.to_string(),
                    });
                }

                Ok(result)
            }
            _ => Ok(result),
        }
    }

    /// Kept open so a later gesture reuses the session, root without asking sudo again, but never forever.
    pub(crate) fn rest_later(self: &Arc<Self>) {
        if !self.purpose.passing() && !(self.options.rests)() {
            return;
        }

        let seen = self.activity.load(Ordering::SeqCst);
        let channel = Arc::downgrade(self);
        let idle = self.options.idle;

        std::thread::spawn(move || {
            std::thread::sleep(idle);

            if let Some(channel) = channel.upgrade()
                && channel.waiting.load(Ordering::SeqCst) == 0
                && channel.activity.load(Ordering::SeqCst) == seen
            {
                channel.rest();
            }
        });
    }

    /// An idle session is closed quietly, without announcing a lost link; the next gesture reopens it.
    fn rest(&self) {
        let session = locked(&self.state).session.take();

        if let Some(session) = session {
            log::debug!("agent {} {} rests", self.server, self.purpose.as_str());
            session.announced.store(false, Ordering::SeqCst);
            session.sever();
        }
    }

    async fn exchange(
        &self,
        cmd: &str,
        params: Option<Value>,
        secrets: Option<Value>,
        on_event: Option<EventSink>,
        timeout: Option<Duration>,
    ) -> Result<Value, CallError> {
        let _turn = self.turn.lock().await;
        let session = self.ensure().await?;

        if let Some(greeting) = locked(&session.greeting).as_ref()
            && !greeting.allows(cmd)
        {
            return Err(Refusal::Missing {
                cmd: cmd.to_owned(),
                agent: greeting.agent_version.clone(),
            }
            .into());
        }

        let timeout = timeout
            .or_else(|| self.options.timeouts.get(cmd).copied())
            .unwrap_or_else(|| call_timeout(cmd, params.as_ref()));

        if !RESUMABLE.contains(&cmd) {
            let request = Outgoing {
                cmd,
                params,
                secrets,
                on_event,
            };

            return self.send(&session, request, timeout, None).await;
        }

        let sink = Arc::new(Mutex::new((HashSet::new(), on_event)));
        let recorder = sink.clone();
        let request = Outgoing {
            cmd,
            params,
            secrets,
            on_event: Some(Box::new(move |event: Event| {
                let mut held = locked(&recorder);
                let (delivered, on_event) = &mut *held;

                if let Some(key) = step_key(&event) {
                    delivered.insert(key);
                }
                if let Some(on_event) = on_event.as_mut() {
                    on_event(event);
                }
            })),
        };
        let started = Instant::now();
        let sent_at = (self.options.now)();

        match self.send(&session, request, timeout, None).await {
            Err(cut) if cut.is_disconnected() => {
                self.resume(cmd, cut, started + timeout, timeout, sent_at, &sink)
                    .await
            }
            other => other,
        }
    }

    /// The agent keeps working through a cut and writes its report before every step, so it is polled to the end.
    async fn resume(
        &self,
        cmd: &str,
        cut: CallError,
        deadline: Instant,
        timeout: Duration,
        sent_at: SystemTime,
        sink: &Mutex<(HashSet<String>, Option<EventSink>)>,
    ) -> Result<Value, CallError> {
        loop {
            let session = self.reconnect(deadline).await?;
            let report = Outgoing {
                cmd: "report",
                params: None,
                secrets: None,
                on_event: None,
            };

            let report = match self
                .send(&session, report, timeout_of("report"), None)
                .await
            {
                Ok(report) => report,
                Err(error) if error.is_disconnected() => continue,
                Err(_) => return Err(cut),
            };

            if !report_of_run(&report, sent_at, self.options.skew) {
                return Err(cut);
            }

            {
                let mut held = locked(sink);
                let (delivered, on_event) = &mut *held;
                let mut ignore = |_: Event| {};
                let target: &mut dyn FnMut(Event) = match on_event.as_mut() {
                    Some(on_event) => on_event,
                    None => &mut ignore,
                };

                replay_steps(&report, delivered, target);
            }

            if let Some(outcome) = finished(&report) {
                log::debug!("agent {} {cmd} resumed", self.server);

                return Ok(outcome);
            }

            if left(deadline).is_zero() {
                return Err(Refusal::Timeout {
                    cmd: cmd.to_owned(),
                    after: timeout,
                }
                .into());
            }

            Timer::after(self.options.poll.min(left(deadline))).await;
        }
    }

    /// Retried until the command's deadline: an sshd restart or a network change outlasts one connection window.
    async fn reconnect(&self, deadline: Instant) -> Result<Arc<Session>, CallError> {
        loop {
            match self.ensure().await {
                Ok(session) => return Ok(session),
                Err(error) => {
                    if locked(&self.state).refusal.is_some() || left(deadline).is_zero() {
                        return Err(error);
                    }

                    Timer::after(self.options.backoff.max.min(left(deadline))).await;
                }
            }
        }
    }

    async fn ensure(&self) -> Result<Arc<Session>, CallError> {
        let deadline = Instant::now() + self.options.connect;
        let mut attempt = 0;

        loop {
            let failures = {
                let state = locked(&self.state);

                if let Some(refusal) = &state.refusal {
                    return Err(refusal.clone());
                }

                if let Some(session) = state
                    .session
                    .as_ref()
                    .filter(|session| session.alive.load(Ordering::SeqCst))
                {
                    return Ok(session.clone());
                }

                state.failures
            };

            if failures > 0 {
                Timer::after(self.backoff(failures).min(left(deadline))).await;
            }

            match self.connect(deadline).await {
                Ok(session) => {
                    locked(&self.state).failures = 0;

                    return Ok(session);
                }
                Err(error) => {
                    let mut state = locked(&self.state);

                    state.failures += 1;

                    if let Some(session) = state.session.take() {
                        session.sever();
                    }

                    if let Some(refusal) = &state.refusal {
                        return Err(refusal.clone());
                    }

                    attempt += 1;

                    if attempt >= self.options.backoff.attempts || left(deadline).is_zero() {
                        return Err(error);
                    }
                }
            }
        }
    }

    fn backoff(&self, failures: u32) -> Duration {
        let doubled = self
            .options
            .backoff
            .first
            .saturating_mul(2u32.saturating_pow(failures.saturating_sub(1)));

        doubled.min(self.options.backoff.max)
    }

    async fn connect(&self, deadline: Instant) -> Result<Arc<Session>, CallError> {
        let spawned = match self.launcher.launch(&self.server, self.purpose) {
            Ok(spawned) => spawned,
            Err(refusal) => {
                if refusal == Refusal::UnknownServer {
                    locked(&self.state).refusal = Some(refusal.clone().into());
                }

                return Err(refusal.into());
            }
        };

        let session = self.start(spawned);

        locked(&self.state).session = Some(session.clone());

        let hello = HelloParams {
            app_version: self.options.app_version.clone(),
            protocol: i64::from(PROTOCOL_VERSION),
            locale: serde_json::from_value(Value::String((self.options.locale)())).ok(),
        };
        let params = serde_json::to_value(hello).ok();
        let timeout = self
            .options
            .timeouts
            .get("hello")
            .copied()
            .unwrap_or_else(|| timeout_of("hello"));
        let hello = Outgoing {
            cmd: "hello",
            params,
            secrets: None,
            on_event: None,
        };
        let answer = self
            .send(&session, hello, timeout, Some(left(deadline)))
            .await;
        let answer = match answer {
            Err(_) if session.sudo_refused.load(Ordering::SeqCst) => {
                let refused = CallError::from(Refusal::SudoRefused {
                    held: (self.options.sudo_held)(&self.server),
                });

                locked(&self.state).refusal = Some(refused.clone());

                Err(refused)
            }
            other => other,
        };

        let greeting = match answer {
            Ok(value) => {
                serde_json::from_value::<HelloResult>(value).map_err(|error| CallError::Shape {
                    cmd: "hello".to_owned(),
                    detail: error.to_string(),
                })
            }
            Err(error) => Err(error),
        };

        match greeting {
            Ok(greeting) => {
                log::debug!(
                    "agent {} {} greeted by {}",
                    self.server,
                    self.purpose.as_str(),
                    greeting.agent_version
                );
                *locked(&session.greeting) = Some(greeting);
                session.announced.store(true, Ordering::SeqCst);
                (self.options.on_channel)(&self.server, self.purpose, ChannelState::Open);

                Ok(session)
            }
            Err(error) => {
                if matches!(
                    error.code(),
                    "protocol_mismatch" | "hello_required" | "privilege_required"
                ) {
                    locked(&self.state).refusal = Some(error.clone());
                }

                Err(error)
            }
        }
    }

    fn start(&self, spawned: Spawned) -> Arc<Session> {
        let Spawned {
            stdin,
            stdout,
            stderr,
            kill,
            reap,
        } = spawned;

        let session = Arc::new(Session {
            stdin: Mutex::new(stdin),
            kill: Mutex::new(kill),
            pending: Mutex::new(None),
            alive: AtomicBool::new(true),
            heard: AtomicBool::new(false),
            announced: AtomicBool::new(false),
            stderr: Mutex::new(String::new()),
            greeting: Mutex::new(None),
            prompts: Mutex::new(Prompts::default()),
            sudo_refused: AtomicBool::new(false),
        });

        let complaints = session.clone();

        std::thread::spawn(move || listen_errors(&complaints, stderr));

        let reader = session.clone();
        let server = self.server.clone();
        let purpose = self.purpose;
        let on_channel = self.options.on_channel.clone();

        std::thread::spawn(move || {
            read_answers(&reader, stdout);

            reader.alive.store(false, Ordering::SeqCst);
            reader.settle(Err(Refusal::Dropped {
                detail: reader.last_complaint(),
            }
            .into()));

            if reader.announced.swap(false, Ordering::SeqCst) {
                on_channel(&server, purpose, ChannelState::Lost);
            }

            reap();
        });

        session
    }

    async fn send(
        &self,
        session: &Arc<Session>,
        request: Outgoing<'_>,
        timeout: Duration,
        arm_on_output: Option<Duration>,
    ) -> Result<Value, CallError> {
        let Outgoing {
            cmd,
            params,
            secrets,
            on_event,
        } = request;

        let id = {
            let mut state = locked(&self.state);
            let id = state.next_id;

            state.next_id += 1;
            id
        };

        let (done, answer) = oneshot::channel();

        *locked(&session.pending) = Some(Pending { id, on_event, done });

        let mut abandon = Abandon {
            session: session.clone(),
            id,
            armed: true,
        };

        let line = serde_json::to_string(&Request::new(id, cmd, params)).unwrap_or_default();
        // Requests are serialised per channel, so the next line is unambiguously this request's secrets.
        let secrets = secrets.map(|secrets| secrets.to_string());
        let written = {
            let mut stdin = locked(&session.stdin);

            writeln!(stdin, "{line}")
                .and_then(|()| match &secrets {
                    Some(secrets) => writeln!(stdin, "{secrets}"),
                    None => Ok(()),
                })
                .and_then(|()| stdin.flush())
        };

        if let Err(error) = written {
            session.settle_if(
                id,
                Err(Refusal::Dropped {
                    detail: error.to_string(),
                }
                .into()),
            );
        }

        let expiry = expire(session.clone(), timeout, arm_on_output);
        let outcome = match select(answer, Box::pin(expiry)).await {
            Either::Left((answered, _)) => answered.unwrap_or_else(|_| {
                Err(Refusal::Dropped {
                    detail: session.last_complaint(),
                }
                .into())
            }),
            Either::Right(((), _)) => {
                let expired = Refusal::Timeout {
                    cmd: cmd.to_owned(),
                    after: timeout,
                };

                if session.settle_if(id, Err(expired.clone().into())) {
                    log::debug!("agent {} {cmd} expired", self.server);
                    session.sever();
                }

                Err(expired.into())
            }
        };

        abandon.armed = false;

        outcome
    }
}

/// A hello is timed from the agent's first byte: ssh's own connection time is not the agent's to answer in.
async fn expire(session: Arc<Session>, timeout: Duration, arm_on_output: Option<Duration>) {
    if let Some(cap) = arm_on_output {
        let until = Instant::now() + cap;

        while !session.heard.load(Ordering::SeqCst) {
            if Instant::now() >= until {
                return;
            }

            Timer::after(HEARD_POLL).await;
        }
    }

    Timer::after(timeout).await;
}

fn left(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

fn read_answers(session: &Session, mut stdout: Box<dyn Read + Send>) {
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];

    loop {
        let read = match stdout.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(read) => read,
        };

        session.heard.store(true, Ordering::SeqCst);
        buffer.extend_from_slice(&chunk[..read]);

        while let Some(cut) = buffer.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = buffer.drain(..=cut).collect();

            session.take(&String::from_utf8_lossy(&line));
        }

        if buffer.len() > LINE_LIMIT {
            session.settle(Err(Refusal::Flooded {
                limit_mib: LINE_LIMIT / (1024 * 1024),
            }
            .into()));
            session.sever();

            return;
        }
    }
}

fn listen_errors(session: &Session, mut stderr: Box<dyn Read + Send>) {
    let mut chunk = [0u8; 4096];

    while let Ok(read) = stderr.read(&mut chunk) {
        if read == 0 {
            return;
        }

        let heard = String::from_utf8_lossy(&chunk[..read]).into_owned();

        // A second prompt means sudo refused the password and would read the hello as the next attempt.
        if locked(&session.prompts).hear(&heard) >= 2
            && !session.sudo_refused.swap(true, Ordering::SeqCst)
        {
            session.sever();
        }

        let mut kept = locked(&session.stderr);

        kept.push_str(&heard);

        let excess = kept.len().saturating_sub(STDERR_KEPT);

        if excess > 0 {
            let cut = (excess..kept.len())
                .find(|at| kept.is_char_boundary(*at))
                .unwrap_or(kept.len());

            kept.drain(..cut);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_split_across_two_chunks_is_counted_once() {
        let mut prompts = Prompts::default();

        assert_eq!(prompts.hear("[sudo] pupitre-su"), 0);
        assert_eq!(prompts.hear("do: "), 1);
        assert_eq!(prompts.hear("Sorry, try again.\npupitre-sudo:"), 2);
    }

    #[test]
    fn a_tail_never_cuts_a_character_in_two() {
        let mut prompts = Prompts::default();

        assert_eq!(prompts.hear("éééééééééééé"), 0);
        assert_eq!(prompts.hear("pupitre-sudo:"), 1);
    }
}
