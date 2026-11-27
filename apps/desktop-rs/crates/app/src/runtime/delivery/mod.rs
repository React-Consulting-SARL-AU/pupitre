//! Electron's `install:agent-send`: the probe, the enrolment, the binary over SSH, then the agent's own enrolment.
//! Laid in the onboarding's `Courier` seam at boot; the onboarding only asks.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use agent_client::agent_binary::{
    AgentDelivery, AgentPayload, BinaryRefusal, SendAgent, agent_payload, send_agent_binary,
};
use agent_client::probe::run_shell_probe;
use agent_client::{AgentClient, Call, CallError, SshTarget};
use contract::AgentError;
use data::host_keys::{SystemSsh, ed25519_fingerprint};
use data::servers::{Server, ServersStore};
use data::ssh_config::app_ssh_paths;
use futures::FutureExt;
use futures::channel::mpsc::UnboundedSender;
use futures::future::LocalBoxFuture;
use gpui::{App, BackgroundExecutor, Task};
use platform::{
    Account, BuildKind, EnrollmentDeps, EnrollmentError, EnrollmentSummary, prepare_agent,
};
use serde_json::{Value, json};

use crate::i18n::spoken;
use crate::runtime::Runtime;
use crate::runtime::folder::SERVERS_FILE;
use crate::runtime::sudo::SudoPasswords;
use crate::stores::account::AccountArea;
use crate::views::onboarding::delivery::{Courier, Delivered, SendPhase, provide};
/// The machine report the onboarding reads, the same script Electron runs.
pub const PROBE_SCRIPT: &str = include_str!("../../../resources/probe.sh");
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(60);
const SEND_TIMEOUT: Duration = Duration::from_secs(180);
/// Only a dropped channel is retried: most cuts fall before the exchange, while the token is still unspent.
const ENROL_RETRIES: usize = 4;
const ENROL_DELAY: Duration = Duration::from_secs(2);

/// The agent a development build carries: `PUPITRE_AGENT_DIST`, else the repository's `apps/agent-rs/dist`.
/// A packaged app carries none and takes no word from its environment: only the platform's signed release goes.
pub fn agent_dist() -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }

    Some(std::env::var_os("PUPITRE_AGENT_DIST").map_or_else(
        || {
            PathBuf::from(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../agent-rs/dist"
            ))
        },
        PathBuf::from,
    ))
}

pub(crate) fn refused(code: &str, message: impl Into<String>) -> CallError {
    CallError::Agent(Box::new(AgentError::new(code, message)))
}

/// What the onboarding shows as is, in the reader's language.
fn enrolment_refused(error: &EnrollmentError) -> CallError {
    let words = &spoken().strings().delivery;

    match error {
        EnrollmentError::Unpublished => CallError::Agent(Box::new(
            AgentError::new("release_not_found", words.unpublished).with_fix(words.unpublished_fix),
        )),
        other => refused(other.code(), other.to_string()),
    }
}

/// The grant the install that follows asks platform-managed things by, as Electron's `noteGrant` writes it:
/// one write of the whole grant, never a field at a time.
pub(crate) fn note_grant(folder: &Path, id: &str, platform_id: &str) {
    let Ok(mut store) = ServersStore::open(folder.join(SERVERS_FILE)) else {
        return;
    };
    let written = store.write(|current| {
        let mut document = current.to_document();

        if let Some(Value::Array(servers)) = document.get_mut("servers") {
            for server in servers.iter_mut().filter(|server| server["id"] == id) {
                let held = &server["grant"];

                server["grant"] = json!({
                    "adopted": held["adopted"].as_bool().unwrap_or(false),
                    "id": platform_id,
                    "keyReady": false,
                    "listed": true,
                    "opened": held["opened"].as_bool().unwrap_or(false),
                    "status": "enrolling",
                });
            }
        }

        document
    });

    if let Err(error) = written {
        log::warn!("servers.json grant of {id}: {error}");
    }
}

pub struct Prepared {
    pub user: String,
    pub payload: AgentPayload,
    pub enrollment: Option<EnrollmentSummary>,
}

/// The delivery's steps, each one call; the order and the retries live in `deliver`.
pub trait Steps {
    /// The machine's architecture.
    fn probe(&self) -> LocalBoxFuture<'_, Result<String, CallError>>;
    /// The enrolment and the verified binary; the grant is noted here, once the platform enrolled the server.
    fn prepare(&self, arch: String) -> LocalBoxFuture<'_, Result<Prepared, CallError>>;
    fn send(&self, prepared: &Prepared) -> LocalBoxFuture<'_, Result<AgentDelivery, CallError>>;
    fn token(&self, platform_server_id: &str) -> Option<String>;
    /// The agent's hello names a platform server: it is enrolled already.
    fn enrolled(&self) -> bool;
    fn enrol(&self, token: &str) -> LocalBoxFuture<'_, Result<(), CallError>>;
    fn ping(&self) -> LocalBoxFuture<'_, Result<(), CallError>>;
    fn pause(&self) -> LocalBoxFuture<'_, ()>;
    fn device_key(&self) -> Option<String>;
    fn trust(&self, public_key: &str) -> LocalBoxFuture<'_, Result<(), CallError>>;
}

/// A cut after the exchange left the machine enrolled: a fresh hello names it, so no spent token is replayed.
async fn exchange_token(steps: &impl Steps, token: &str) -> Result<(), CallError> {
    if steps.enrolled() {
        return Ok(());
    }

    let mut answer = steps.enrol(token).await;

    for _ in 0..ENROL_RETRIES {
        match &answer {
            Err(error) if error.is_disconnected() => {}
            _ => break,
        }

        steps.pause().await;

        if steps.ping().await.is_ok() && steps.enrolled() {
            return Ok(());
        }

        answer = steps.enrol(token).await;
    }

    answer
}

/// The root of trust of decision 0014: laid over the app's own session, never by the platform.
fn bare_key(line: &str) -> String {
    line.split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

pub async fn deliver(
    steps: &impl Steps,
    phases: &UnboundedSender<SendPhase>,
) -> Result<Delivered, CallError> {
    let _ = phases.unbounded_send(SendPhase::Reading);
    let arch = steps.probe().await?;

    let _ = phases.unbounded_send(SendPhase::Enrolling);
    let prepared = steps.prepare(arch).await?;

    let _ = phases.unbounded_send(SendPhase::Sending);
    let delivery = steps.send(&prepared).await?;

    let _ = phases.unbounded_send(SendPhase::Starting);

    if let Some(token) = prepared
        .enrollment
        .as_ref()
        .and_then(|summary| steps.token(&summary.server_id))
    {
        exchange_token(steps, &token).await?;
    }

    if let Some(key) = steps.device_key() {
        match steps.trust(&bare_key(&key)).await {
            Err(error) if error.code() == "unknown_command" => {}
            other => other?,
        }
    }

    Ok(Delivered {
        arch: delivery.arch,
        sha256: delivery.sha256,
        bytes: delivery.bytes as u64,
        path: delivery.path,
        enrollment: prepared.enrollment,
    })
}

/// Blocking: the platform, the release download and its signature check.
fn prepare(
    account: &Account,
    folder: &Path,
    home: &Path,
    server_id: &str,
    arch: &str,
    build: BuildKind,
) -> Result<Prepared, CallError> {
    let store = ServersStore::open(folder.join(SERVERS_FILE))
        .map_err(|error| refused("internal", error.to_string()))?;
    let server = store
        .by_id(server_id)
        .cloned()
        .ok_or_else(|| refused("bad_request", format!("no server {server_id}")))?;
    let paths = app_ssh_paths(folder, home);
    let dist = agent_dist();
    let embedded = |wanted: &str| match &dist {
        Some(dist) => agent_payload(dist, wanted),
        None => Err(BinaryRefusal::Arch {
            arch: wanted.to_owned(),
        }),
    };
    let bind = |id: &str, platform_id: &str| note_grant(folder, id, platform_id);
    let fingerprint =
        |held: &Server| ed25519_fingerprint(&SystemSsh, &held.host, held.port, &paths);

    let prepared = prepare_agent(
        &server,
        arch,
        &EnrollmentDeps {
            account,
            embedded: &embedded,
            build,
            release_key: contract::schema::RELEASE_PUBLIC_KEY,
            bind: &bind,
            host_fingerprint: &fingerprint,
        },
    )
    .map_err(|error| enrolment_refused(&error))?;

    Ok(Prepared {
        user: server.user,
        payload: prepared.payload,
        enrollment: prepared.enrollment,
    })
}

/// The steps over the real machine: SSH for the probe and the binary, the platform, then the agent.
struct SystemSteps {
    server: String,
    folder: PathBuf,
    home: PathBuf,
    ssh: PathBuf,
    target: SshTarget,
    account: Arc<Account>,
    client: Arc<AgentClient>,
    /// Rides the first line of stdin, never the command line.
    password: Option<String>,
    build: BuildKind,
    agent_platform_url: String,
    executor: BackgroundExecutor,
}

impl Steps for SystemSteps {
    fn probe(&self) -> LocalBoxFuture<'_, Result<String, CallError>> {
        let (ssh, args) = (self.ssh.clone(), self.target.args.clone());

        self.executor
            .spawn(async move { run_shell_probe(&ssh, &args, PROBE_SCRIPT, PROBE_TIMEOUT) })
            .map(|probed| {
                probed
                    .map(|probe| probe.arch)
                    .map_err(|failure| refused("disconnected", failure.to_string()))
            })
            .boxed_local()
    }

    fn prepare(&self, arch: String) -> LocalBoxFuture<'_, Result<Prepared, CallError>> {
        let (account, folder, home, server, build) = (
            self.account.clone(),
            self.folder.clone(),
            self.home.clone(),
            self.server.clone(),
            self.build,
        );

        self.executor
            .spawn(async move { prepare(&account, &folder, &home, &server, &arch, build) })
            .boxed_local()
    }

    fn send(&self, prepared: &Prepared) -> LocalBoxFuture<'_, Result<AgentDelivery, CallError>> {
        let (ssh, args, password) = (
            self.ssh.clone(),
            self.target.args.clone(),
            self.password.clone(),
        );
        let (user, payload) = (prepared.user.clone(), prepared.payload.clone());

        self.executor
            .spawn(async move {
                send_agent_binary(&SendAgent {
                    ssh: &ssh,
                    args: &args,
                    payload: &payload,
                    user: &user,
                    password: password.as_deref(),
                    timeout: SEND_TIMEOUT,
                })
            })
            .map(|sent| sent.map_err(|refusal| refused(refusal.code(), refusal.to_string())))
            .boxed_local()
    }

    fn token(&self, platform_server_id: &str) -> Option<String> {
        self.account.take_enrollment_token(platform_server_id)
    }

    fn enrolled(&self) -> bool {
        self.client
            .session(&self.server)
            .and_then(|hello| hello.server_id)
            .is_some()
    }

    fn enrol(&self, token: &str) -> LocalBoxFuture<'_, Result<(), CallError>> {
        self.client
            .request(
                &self.server,
                "enroll",
                Some(json!({ "platform_url": self.agent_platform_url, "secrets_stdin": true })),
                Call::new().secrets(json!({ "enrollment_token": token })),
            )
            .map(|answer| answer.map(|_| ()))
            .boxed_local()
    }

    fn ping(&self) -> LocalBoxFuture<'_, Result<(), CallError>> {
        self.client
            .request(&self.server, "ping", None, Call::new())
            .map(|answer| answer.map(|_| ()))
            .boxed_local()
    }

    fn pause(&self) -> LocalBoxFuture<'_, ()> {
        self.executor.timer(ENROL_DELAY).map(|_| ()).boxed_local()
    }

    fn device_key(&self) -> Option<String> {
        self.account
            .state()
            .view
            .device
            .map(|device| device.public_key)
    }

    fn trust(&self, public_key: &str) -> LocalBoxFuture<'_, Result<(), CallError>> {
        self.client
            .request(
                &self.server,
                "keys.trust",
                Some(json!({ "public_key": public_key })),
                Call::new(),
            )
            .map(|answer| answer.map(|_| ()))
            .boxed_local()
    }
}

pub struct AgentCourier;

impl Courier for AgentCourier {
    fn send(
        &self,
        server: &str,
        phases: UnboundedSender<SendPhase>,
        cx: &mut App,
    ) -> Task<Result<Delivered, CallError>> {
        let Some(folder) = Runtime::data_folder(cx) else {
            return Task::ready(Err(refused("bad_request", "this run keeps no servers")));
        };
        let Some(target) = Runtime::ssh_target(cx, server) else {
            return Task::ready(Err(CallError::from(agent_client::Refusal::UnknownServer)));
        };
        let runtime = Runtime::get(cx);
        let steps = SystemSteps {
            server: server.to_owned(),
            folder,
            home: runtime.home.clone(),
            ssh: runtime.ssh.clone(),
            target,
            client: runtime.client.clone(),
            build: runtime.platform.build_kind(),
            agent_platform_url: runtime.platform.agent_platform_url(),
            account: AccountArea::get(cx).read(cx).platform(),
            password: SudoPasswords::get(cx).password_for(server),
            executor: cx.background_executor().clone(),
        };

        cx.spawn(async move |_| deliver(&steps, &phases).await)
    }
}

/// Called at boot for a run that reaches real servers; the demo lays its own courier.
pub fn install(cx: &mut App) {
    provide(Rc::new(AgentCourier), cx);
}

#[cfg(test)]
mod tests;
