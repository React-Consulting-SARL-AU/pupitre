use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use contract::{Event, HelloResult};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::channel::{Channel, EventSink};
use crate::error::CallError;
use crate::launch::{Launcher, Purpose};
use crate::routing::purpose_of;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelState {
    Open,
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backoff {
    pub first: Duration,
    pub max: Duration,
    pub attempts: u32,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            first: Duration::from_millis(250),
            max: Duration::from_secs(15),
            attempts: 4,
        }
    }
}

type OnChannel = dyn Fn(&str, Purpose, ChannelState) + Send + Sync;

pub struct ClientOptions {
    pub app_version: String,
    /// Sent at `hello`: an open channel keeps the locale it greeted with, the next one leaves with the new one.
    pub locale: Arc<dyn Fn() -> String + Send + Sync>,
    /// Long commands get thirty minutes to run, never to connect: a refused channel must surface quickly.
    pub connect: Duration,
    pub backoff: Backoff,
    pub timeouts: HashMap<String, Duration>,
    pub on_channel: Arc<OnChannel>,
    pub sudo_held: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    pub now: Arc<dyn Fn() -> SystemTime + Send + Sync>,
    /// How often a resumed install reads the report until it is finished.
    pub poll: Duration,
    /// The previous run's report stays until the new config validates; a wider window lets it pass for this run.
    pub skew: Duration,
    /// How long an idle passing session, or any session while `rests`, stays open.
    pub idle: Duration,
    /// Every channel, not only the passing ones, closes once idle: nothing on screen is waiting on it.
    pub rests: Arc<dyn Fn() -> bool + Send + Sync>,
    /// A result off the contract is logged; in development every command's is weighed.
    pub validate_results: bool,
    /// Results that end up in an ssh command line or a local path: refused when off the contract, in every build.
    pub enforced_results: HashSet<String>,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            app_version: "0.1.0".to_owned(),
            locale: Arc::new(|| "en".to_owned()),
            connect: Duration::from_secs(30),
            backoff: Backoff::default(),
            timeouts: HashMap::new(),
            on_channel: Arc::new(|_, _, _| {}),
            sudo_held: Arc::new(|_| true),
            now: Arc::new(SystemTime::now),
            poll: Duration::from_secs(3),
            skew: Duration::from_secs(60),
            idle: Duration::from_secs(60),
            rests: Arc::new(|| false),
            validate_results: false,
            enforced_results: HashSet::new(),
        }
    }
}

#[derive(Default)]
pub struct Call {
    polled: bool,
    privileged: bool,
    pub(crate) timeout: Option<Duration>,
    pub(crate) on_event: Option<EventSink>,
    pub(crate) secrets: Option<Value>,
    pub(crate) on_queued: Option<Box<dyn FnOnce() + Send>>,
}

impl Call {
    pub fn new() -> Self {
        Self::default()
    }

    /// Timer reads ride the beat channel so a click never queues behind a poll the reader did not ask for.
    pub fn polled(mut self) -> Self {
        self.polled = true;
        self
    }

    /// Forces the root channel: used to prove the sudo password this computer is about to keep.
    pub fn privileged(mut self) -> Self {
        self.privileged = true;
        self
    }

    /// Written as the line after the request, never inside it, so no trace of the request carries them.
    pub fn secrets(mut self, secrets: Value) -> Self {
        self.secrets = Some(secrets);
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    pub fn on_event(mut self, on_event: impl FnMut(Event) + Send + 'static) -> Self {
        self.on_event = Some(Box::new(on_event));
        self
    }

    /// Told when the command waits behind another on its channel, so the screen can say so.
    pub fn on_queued(mut self, on_queued: impl FnOnce() + Send + 'static) -> Self {
        self.on_queued = Some(Box::new(on_queued));
        self
    }
}

/// One client for every server; per server, one ssh session per purpose, never one per call.
pub struct AgentClient {
    launcher: Arc<dyn Launcher>,
    options: Arc<ClientOptions>,
    channels: Mutex<HashMap<(String, Purpose), Arc<Channel>>>,
}

impl AgentClient {
    pub fn new(launcher: Arc<dyn Launcher>, options: ClientOptions) -> Self {
        Self {
            launcher,
            options: Arc::new(options),
            channels: Mutex::new(HashMap::new()),
        }
    }

    fn channel(&self, server: &str, purpose: Purpose) -> Arc<Channel> {
        let mut channels = self.channels.lock().unwrap_or_else(PoisonError::into_inner);

        channels
            .entry((server.to_owned(), purpose))
            .or_insert_with(|| {
                Arc::new(Channel::new(
                    server,
                    purpose,
                    self.launcher.clone(),
                    self.options.clone(),
                ))
            })
            .clone()
    }

    /// The first free session of the purpose, else the one with the fewest calls ahead.
    fn lane(&self, server: &str, purpose: Purpose) -> Arc<Channel> {
        let ahead = |lane: &Purpose| {
            self.existing(server, *lane)
                .map_or(0, |channel| channel.ahead())
        };
        let lane = purpose.lanes().into_iter().min_by_key(ahead);

        self.channel(server, lane.unwrap_or(purpose))
    }

    pub async fn request(
        &self,
        server: &str,
        cmd: &str,
        params: Option<Value>,
        call: Call,
    ) -> Result<Value, CallError> {
        let purpose = if call.privileged {
            Purpose::Privileged
        } else {
            purpose_of(cmd, params.as_ref(), call.polled)
        };
        let channel = self.lane(server, purpose);

        channel.run(cmd, params, call).await
    }

    pub async fn call<R: DeserializeOwned>(
        &self,
        server: &str,
        cmd: &str,
        params: impl Serialize,
        call: Call,
    ) -> Result<R, CallError> {
        let params = serde_json::to_value(params)
            .ok()
            .filter(|value| !value.is_null());
        let result = self.request(server, cmd, params, call).await?;

        serde_json::from_value(result).map_err(|error| CallError::Shape {
            cmd: cmd.to_owned(),
            detail: error.to_string(),
        })
    }

    /// Any open channel greets the same agent: the beat may be up before a gesture opened control.
    pub fn session(&self, server: &str) -> Option<HelloResult> {
        Purpose::ALL
            .iter()
            .find_map(|purpose| self.existing(server, *purpose)?.greeting())
    }

    fn existing(&self, server: &str, purpose: Purpose) -> Option<Arc<Channel>> {
        self.channels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&(server.to_owned(), purpose))
            .cloned()
    }

    /// The app starts to rest: the sessions already open close too, once idle.
    pub fn rest(&self) {
        let open: Vec<_> = self
            .channels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();

        for channel in open {
            channel.rest_later();
        }
    }

    pub fn close(&self, server: &str) {
        let closed: Vec<_> = {
            let mut channels = self.channels.lock().unwrap_or_else(PoisonError::into_inner);

            Purpose::ALL
                .iter()
                .filter_map(|purpose| channels.remove(&(server.to_owned(), *purpose)))
                .collect()
        };

        for channel in closed {
            channel.close();
        }
    }

    pub fn close_all(&self) {
        let closed: Vec<_> = self
            .channels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain()
            .map(|(_, channel)| channel)
            .collect();

        for channel in closed {
            channel.close();
        }
    }
}

impl Drop for AgentClient {
    fn drop(&mut self) {
        self.close_all();
    }
}
