//! Electron's `install:agent-send`: the probe, the enrolment, the binary over SSH, then the agent's own enrolment.
//! Laid in the onboarding's `Courier` seam at boot; the onboarding only asks.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use agent_client::agent_binary::{SendAgent, agent_payload, send_agent_binary};
use agent_client::probe::run_shell_probe;
use agent_client::{AgentClient, Call, CallError};
use contract::AgentError;
use data::host_keys::{SystemSsh, ed25519_fingerprint};
use data::servers::{Server, ServersStore};
use data::ssh_config::app_ssh_paths;
use futures::channel::mpsc::UnboundedSender;
use gpui::{App, BackgroundExecutor, Task};
use platform::{Account, BuildKind, EnrollmentDeps, prepare_agent};
use serde_json::{Value, json};

use crate::runtime::Runtime;
use crate::runtime::folder::SERVERS_FILE;
use crate::runtime::sudo::SudoPasswords;
use crate::stores::account::AccountArea;
use crate::views::onboarding::delivery::{Courier, Delivered, SendPhase, provide};

/// The key the release pipeline signs every published agent with (`apps/desktop/src/main/agent-release.ts`).
const AGENT_RELEASE_PUBLIC_KEY: &str = "hs05klwUQPR+pNnh7lVme+DKN5SUNC3+OGKrEBTOr48=";
/// The machine report the onboarding reads, the same script Electron runs.
pub const PROBE_SCRIPT: &str = include_str!("../../../../../desktop/resources/probe.sh");
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);
const SEND_TIMEOUT: Duration = Duration::from_secs(180);
const ENROL_ATTEMPTS: usize = 4;
const ENROL_DELAY: Duration = Duration::from_secs(2);

/// The agent a development build carries: `PUPITRE_AGENT_DIST`, else the repository's `apps/agent/dist`.
fn agent_dist() -> PathBuf {
    std::env::var_os("PUPITRE_AGENT_DIST").map_or_else(
        || PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../agent/dist")),
        PathBuf::from,
    )
}

fn refused(code: &str, message: impl Into<String>) -> CallError {
    CallError::Agent(Box::new(AgentError::new(code, message)))
}

/// The grant the install that follows asks platform-managed things by, as Electron's `noteGrant` writes it.
fn note_grant(folder: &Path, id: &str, platform_id: &str) {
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

struct Prepared {
    server: Server,
    payload: agent_client::agent_binary::AgentPayload,
    enrollment: Option<platform::EnrollmentSummary>,
}

/// Blocking: the platform, the release download and its signature check.
fn prepare(
    account: &Account,
    folder: &Path,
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
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let paths = app_ssh_paths(folder, &home);
    let dist = agent_dist();
    let embedded = |wanted: &str| agent_payload(&dist, wanted);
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
            release_key: AGENT_RELEASE_PUBLIC_KEY,
            bind: &bind,
            host_fingerprint: &fingerprint,
        },
    )
    .map_err(|error| refused(error.code(), error.to_string()))?;

    Ok(Prepared {
        server,
        payload: prepared.payload,
        enrollment: prepared.enrollment,
    })
}

/// A cut after the exchange left the machine enrolled: a fresh hello names it, so no spent token is replayed.
async fn exchange_token(
    client: &AgentClient,
    server: &str,
    platform_url: &str,
    token: &str,
    executor: &BackgroundExecutor,
) -> Result<(), CallError> {
    let enrolled = |client: &AgentClient| {
        client
            .session(server)
            .and_then(|hello| hello.server_id)
            .is_some()
    };
    let send = || {
        client.request(
            server,
            "enroll",
            Some(json!({ "platform_url": platform_url, "secrets_stdin": true })),
            Call::new().secrets(json!({ "enrollment_token": token })),
        )
    };

    if enrolled(client) {
        return Ok(());
    }

    let mut answer = send().await;

    for _ in 0..ENROL_ATTEMPTS {
        match &answer {
            Err(error) if error.is_disconnected() => {}
            _ => break,
        }

        executor.timer(ENROL_DELAY).await;

        if client
            .request(server, "ping", None, Call::new())
            .await
            .is_ok()
            && enrolled(client)
        {
            return Ok(());
        }

        answer = send().await;
    }

    answer.map(|_| ())
}

/// The root of trust of decision 0014: laid over the app's own session, never by the platform.
async fn trust_device(client: &AgentClient, server: &str, key: &str) -> Result<(), CallError> {
    let bare = key.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    let answer = client
        .request(
            server,
            "keys.trust",
            Some(json!({ "public_key": bare })),
            Call::new(),
        )
        .await;

    match answer {
        Err(error) if error.code() == "unknown_command" => Ok(()),
        other => other.map(|_| ()),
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
        let (ssh, address, client) = (
            runtime.ssh.clone(),
            runtime.platform.clone(),
            runtime.client.clone(),
        );
        let account: Arc<Account> = AccountArea::get(cx).read(cx).platform();
        let password = SudoPasswords::get(cx).password_for(server);
        let server = server.to_owned();
        let executor = cx.background_executor().clone();

        cx.spawn(async move |_| {
            let _ = phases.unbounded_send(SendPhase::Reading);

            let args = target.args.clone();
            let probe_ssh = ssh.clone();
            let probe = executor
                .spawn(
                    async move { run_shell_probe(&probe_ssh, &args, PROBE_SCRIPT, PROBE_TIMEOUT) },
                )
                .await
                .map_err(|failure| refused("disconnected", failure.to_string()))?;

            let _ = phases.unbounded_send(SendPhase::Enrolling);

            let (arch, held_account, held_folder, id) = (
                probe.arch.clone(),
                account.clone(),
                folder.clone(),
                server.clone(),
            );
            let build = address.build_kind();
            let prepared = executor
                .spawn(async move { prepare(&held_account, &held_folder, &id, &arch, build) })
                .await?;

            let _ = phases.unbounded_send(SendPhase::Sending);

            let user = prepared.server.user.clone();
            let args = target.args.clone();
            let payload = prepared.payload.clone();
            let delivery = executor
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
                .await
                .map_err(|refusal| refused(refusal.code(), refusal.to_string()))?;

            let _ = phases.unbounded_send(SendPhase::Starting);

            if let Some(summary) = prepared.enrollment.as_ref()
                && let Some(token) = account.take_enrollment_token(&summary.server_id)
            {
                let platform_url = address.agent_platform_url();

                exchange_token(&client, &server, &platform_url, &token, &executor).await?;
            }

            if let Some(device) = account.state().view.device {
                trust_device(&client, &server, &device.public_key).await?;
            }

            Ok(Delivered {
                arch: delivery.arch,
                sha256: delivery.sha256,
                bytes: delivery.bytes as u64,
                path: delivery.path,
                enrollment: prepared.enrollment,
            })
        })
    }
}

/// Called at boot for a run that reaches real servers; the demo lays its own courier.
pub fn install(cx: &mut App) {
    provide(Rc::new(AgentCourier), cx);
}
