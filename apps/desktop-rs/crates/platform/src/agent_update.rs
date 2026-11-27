use std::cmp::Ordering;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Mutex, MutexGuard, PoisonError};

use agent_client::agent_binary::{CarriedAgent, CarriedRelease};
use agent_client::probe::ProbeFailure;
use agent_client::{AgentClient, Call, CallError};
use contract::compat::{Compatibility, agent_floor_for, compatibility};
use contract::schema::{
    AgentMigrateResult, AgentUpgradeResult, ConfigRevision, ConfigState, InstallResult, License,
    ProbeResult, ProbeResultVerdictKind, ProbeResultVerdictLevel, SnapshotResult,
};
use contract::{Event, HelloResult};
use futures::channel::oneshot;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::models::LatestAgentRelease;

/// The agent calls an update needs, so a test can stand in for the server.
pub trait AgentRequests {
    fn request(
        &self,
        server: &str,
        cmd: &str,
        params: Option<Value>,
        call: Call,
    ) -> impl Future<Output = Result<Value, CallError>>;
    fn close(&self, server: &str);
    fn session(&self, server: &str) -> Option<HelloResult>;
}

impl AgentRequests for AgentClient {
    fn request(
        &self,
        server: &str,
        cmd: &str,
        params: Option<Value>,
        call: Call,
    ) -> impl Future<Output = Result<Value, CallError>> {
        AgentClient::request(self, server, cmd, params, call)
    }

    fn close(&self, server: &str) {
        AgentClient::close(self, server);
    }

    fn session(&self, server: &str) -> Option<HelloResult> {
        AgentClient::session(self, server)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferSource {
    Platform,
    App,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentOffer {
    pub agent: CarriedAgent,
    pub source: OfferSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionOrder {
    Ahead,
    Same,
    Behind,
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentUpdateState {
    pub installed: Option<String>,
    /// `None` for an agent from before the ledger.
    pub config: Option<ConfigRevision>,
    pub offer: Option<AgentOffer>,
    pub order: VersionOrder,
    pub platform: bool,
    pub verdict: Compatibility,
    /// The oldest agent this version of the app knows how to drive.
    pub floor: Option<&'static str>,
}

/// `agent.upgrade` then `agent.migrate`, never the other way; `migration` is `None` for a pre-ledger agent.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentUpgradeOutcome {
    pub upgrade: AgentUpgradeResult,
    pub migration: Option<AgentMigrateResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineFacts {
    pub arch: String,
    pub version: Option<String>,
    pub license: Option<License>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum UpdateError {
    #[error(transparent)]
    Agent(#[from] CallError),
    #[error(transparent)]
    Probe(#[from] ProbeFailure),
    #[error("neither the platform nor this app holds an agent for {arch}")]
    NoBinary { arch: String },
    #[error("the agent {version} this app carries for {arch} is not signed")]
    Unsigned { arch: String, version: String },
    #[error("the server declares no module {module}")]
    Undeclared { module: String },
}

impl UpdateError {
    pub fn code(&self) -> &str {
        match self {
            Self::Agent(error) => error.code(),
            Self::Probe(ProbeFailure::Timeout { .. }) => "timeout",
            Self::Probe(ProbeFailure::Unreachable { .. }) => "disconnected",
            Self::Undeclared { .. } => "module_not_found",
            Self::Probe(ProbeFailure::Unreadable)
            | Self::NoBinary { .. }
            | Self::Unsigned { .. } => "internal",
        }
    }
}

/// The agent refuses on its own; this only lets the app say why before a button that would be refused.
pub fn owes_migration(config: Option<&ConfigRevision>) -> bool {
    config.is_some_and(|config| config.state != ConfigState::Current)
}

/// `restricted` lost the platform seven days ago and `dev` never had it: neither can sign an update.
pub fn platform_answers(license: Option<License>) -> bool {
    matches!(license, Some(License::Valid | License::Grace))
}

pub fn version_core(version: &str) -> Option<[u64; 3]> {
    let trimmed = version.trim();
    let bare = trimmed.strip_prefix('v').unwrap_or(trimmed);
    let end = bare.find(['-', '+']).unwrap_or(bare.len());
    let mut parts = bare[..end].split('.');
    let mut next = || {
        parts
            .next()
            .filter(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))?
            .parse::<u64>()
            .ok()
    };
    let core = [next()?, next()?, next()?];

    parts.next().is_none().then_some(core)
}

/// A non-semver build (`git describe` on an untagged commit) compares to nothing, so no update is offered.
pub fn compare_versions(left: &str, right: &str) -> Option<Ordering> {
    Some(version_core(left)?.cmp(&version_core(right)?))
}

pub fn order_of(offered: Option<&str>, installed: Option<&str>) -> VersionOrder {
    match offered
        .zip(installed)
        .and_then(|(offered, installed)| compare_versions(offered, installed))
    {
        None => VersionOrder::Unknown,
        Some(Ordering::Equal) => VersionOrder::Same,
        Some(Ordering::Greater) => VersionOrder::Ahead,
        Some(Ordering::Less) => VersionOrder::Behind,
    }
}

pub fn verdict_of(app_version: &str, installed: Option<&str>) -> Compatibility {
    installed.map_or(Compatibility::Unknown, |installed| {
        compatibility(app_version, installed)
    })
}

/// The shell probe compares no version: an agent of an older generation refuses `hello`, so only its binary can be replaced.
pub fn judged_for_app(probe: ProbeResult, app_version: &str) -> ProbeResult {
    let outdated =
        verdict_of(app_version, probe.agent_version.as_deref()) == Compatibility::AgentTooOld;

    if probe.verdict.kind != ProbeResultVerdictKind::Managed || !outdated {
        return probe;
    }

    let mut judged = probe;
    judged.verdict.level = ProbeResultVerdictLevel::Warning;
    judged.verdict.up_to_date = Some(false);

    judged
}

/// The last resort when the protocol refuses to answer a gesture.
pub type ShellProbe = dyn Fn(&str) -> Result<ProbeResult, ProbeFailure>;

pub struct AgentUpdateDeps<'a, C: AgentRequests> {
    pub client: &'a C,
    pub probe: &'a ShellProbe,
    pub carried: &'a dyn Fn(&str) -> Option<CarriedRelease>,
    pub published: &'a dyn Fn(&str) -> Option<LatestAgentRelease>,
    pub declared: &'a dyn Fn(&str) -> Result<Vec<String>, CallError>,
    pub app_version: &'a str,
}

fn read<T: DeserializeOwned>(cmd: &str, value: Value) -> Result<T, CallError> {
    serde_json::from_value(value).map_err(|error| CallError::Shape {
        cmd: cmd.to_owned(),
        detail: error.to_string(),
    })
}

/// Timer reads never fall back on the probe: against an unreachable server it would pile an ssh on every tick.
pub async fn machine_facts<C: AgentRequests>(
    server: &str,
    client: &C,
    probe: Option<&ShellProbe>,
    polled: bool,
) -> Result<MachineFacts, UpdateError> {
    let call = if polled {
        Call::new().polled()
    } else {
        Call::new()
    };
    let snapshot = client
        .request(server, "snapshot", None, call)
        .await
        .and_then(|value| read::<SnapshotResult>("snapshot", value));

    let refused = match snapshot {
        Ok(snapshot) => {
            return Ok(MachineFacts {
                arch: snapshot.machine.arch.as_str().to_owned(),
                version: Some(snapshot.machine.agent_version),
                license: Some(snapshot.license),
            });
        }
        Err(error) => error,
    };

    let Some(probe) = probe else {
        return Err(refused.into());
    };

    let probed = probe(server)?;

    Ok(MachineFacts {
        arch: probed.arch,
        version: probed.agent_version,
        license: None,
    })
}

pub fn offer_for<C: AgentRequests>(
    arch: &str,
    platform: bool,
    deps: &AgentUpdateDeps<'_, C>,
) -> Option<AgentOffer> {
    let app = (deps.carried)(arch).map(|carried| AgentOffer {
        agent: CarriedAgent {
            signed: carried.signature.is_some() || platform,
            ..carried.agent
        },
        source: OfferSource::App,
    });

    if !platform {
        return app;
    }

    let Some(release) = (deps.published)(arch) else {
        return app;
    };

    let published = AgentOffer {
        agent: CarriedAgent {
            version: release.version,
            arch: arch.to_owned(),
            notes: Vec::new(),
            signed: true,
        },
        source: OfferSource::Platform,
    };

    match app {
        Some(app)
            if order_of(Some(&app.agent.version), Some(&published.agent.version))
                == VersionOrder::Ahead =>
        {
            Some(app)
        }
        _ => Some(published),
    }
}

pub async fn read_agent_update<C: AgentRequests>(
    server: &str,
    deps: &AgentUpdateDeps<'_, C>,
) -> Result<AgentUpdateState, UpdateError> {
    let facts = machine_facts(server, deps.client, None, true).await?;
    let platform = platform_answers(facts.license);
    let offer = offer_for(&facts.arch, platform, deps);

    Ok(AgentUpdateState {
        config: deps
            .client
            .session(server)
            .and_then(|session| session.config),
        floor: agent_floor_for(deps.app_version),
        order: order_of(
            offer.as_ref().map(|offer| offer.agent.version.as_str()),
            facts.version.as_deref(),
        ),
        verdict: verdict_of(deps.app_version, facts.version.as_deref()),
        installed: facts.version,
        offer,
        platform,
    })
}

type Followers = Vec<oneshot::Sender<Result<AgentUpdateState, UpdateError>>>;

/// Reads of one server that land while another is in flight share its answer.
#[derive(Default)]
pub struct SharedReads {
    waiting: Mutex<HashMap<String, Followers>>,
}

/// Frees the server's place if the leading read is dropped before it answers.
struct Leading<'a> {
    reads: &'a SharedReads,
    server: &'a str,
    answered: bool,
}

impl Leading<'_> {
    fn followers(mut self) -> Followers {
        self.answered = true;
        self.reads.waiting().remove(self.server).unwrap_or_default()
    }
}

impl Drop for Leading<'_> {
    fn drop(&mut self) {
        if !self.answered {
            self.reads.waiting().remove(self.server);
        }
    }
}

impl SharedReads {
    fn waiting(&self) -> MutexGuard<'_, HashMap<String, Followers>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The beat asks every fifteen seconds: a slower server would otherwise have its reads pile up.
    pub async fn read<C: AgentRequests>(
        &self,
        server: &str,
        deps: &AgentUpdateDeps<'_, C>,
    ) -> Result<AgentUpdateState, UpdateError> {
        let follower = {
            let mut waiting = self.waiting();

            match waiting.get_mut(server) {
                Some(followers) => {
                    let (sender, receiver) = oneshot::channel();
                    followers.push(sender);
                    Some(receiver)
                }
                None => {
                    waiting.insert(server.to_owned(), Vec::new());
                    None
                }
            }
        };

        let Some(receiver) = follower else {
            let leading = Leading {
                reads: self,
                server,
                answered: false,
            };
            let read = read_agent_update(server, deps).await;

            for follower in leading.followers() {
                let _ = follower.send(read.clone());
            }

            return read;
        };

        // A leader dropped before answering leaves its followers to read for themselves.
        match receiver.await {
            Ok(shared) => shared,
            Err(_) => read_agent_update(server, deps).await,
        }
    }
}

/// `unknown_command` is an agent from before the ledger: nothing to migrate, not a failure.
pub async fn run_migrate<C: AgentRequests>(
    server: &str,
    client: &C,
) -> Result<Option<AgentMigrateResult>, UpdateError> {
    match client
        .request(server, "agent.migrate", None, Call::new())
        .await
    {
        Ok(value) => Ok(Some(read("agent.migrate", value)?)),
        Err(error) if error.code() == "unknown_command" => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// The agent fetches a published version's signature itself; only a carried version's travels with the request.
pub async fn run_agent_upgrade<C: AgentRequests>(
    server: &str,
    on_event: impl FnMut(Event) + Send + 'static,
    deps: &AgentUpdateDeps<'_, C>,
) -> Result<AgentUpgradeOutcome, UpdateError> {
    let facts = machine_facts(server, deps.client, Some(deps.probe), false).await?;
    let platform = platform_answers(facts.license);
    let offer = offer_for(&facts.arch, platform, deps).ok_or_else(|| UpdateError::NoBinary {
        arch: facts.arch.clone(),
    })?;
    let signature = match offer.source {
        OfferSource::Platform => None,
        OfferSource::App => (deps.carried)(&facts.arch).and_then(|carried| carried.signature),
    };

    if offer.source == OfferSource::App && signature.is_none() && !platform {
        return Err(UpdateError::Unsigned {
            arch: facts.arch,
            version: offer.agent.version,
        });
    }

    let params = match signature {
        Some(signature) => json!({ "signature": signature, "version": offer.agent.version }),
        None => json!({ "version": offer.agent.version }),
    };
    let upgraded = deps
        .client
        .request(
            server,
            "agent.upgrade",
            Some(params),
            Call::new().on_event(on_event),
        )
        .await?;
    let upgrade = read::<AgentUpgradeResult>("agent.upgrade", upgraded)?;

    // The binary was swapped by rename: the serving process keeps the old file, only a new session reaches the new one.
    deps.client.close(server);

    Ok(AgentUpgradeOutcome {
        migration: run_migrate(server, deps.client).await?,
        upgrade,
    })
}

pub async fn run_module_upgrade<C: AgentRequests>(
    server: &str,
    modules: &[String],
    on_event: impl FnMut(Event) + Send + 'static,
    deps: &AgentUpdateDeps<'_, C>,
) -> Result<InstallResult, UpdateError> {
    let declared = (deps.declared)(server)?;

    if let Some(stranger) = modules.iter().find(|id| !declared.contains(id)) {
        return Err(UpdateError::Undeclared {
            module: stranger.clone(),
        });
    }

    let params = if modules.is_empty() {
        json!({})
    } else {
        json!({ "modules": modules })
    };
    let answer = deps
        .client
        .request(
            server,
            "upgrade",
            Some(params),
            Call::new().on_event(on_event),
        )
        .await?;

    Ok(read("upgrade", answer)?)
}
