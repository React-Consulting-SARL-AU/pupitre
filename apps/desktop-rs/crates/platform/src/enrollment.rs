use agent_client::agent_binary::{AgentPayload, BinaryRefusal};
use data::servers::Server;

use crate::account::{Account, AccountError, Enrollment};
use crate::address::BuildKind;
use crate::fleet::ServerGrant;
use crate::models::{EnrollInput, EnrollProbe, ReleaseChannel};
use crate::release::{ReleaseFingerprint, ReleaseRefusal, check_agent_release};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnrollmentSummary {
    pub server_id: String,
    pub version: String,
    pub channel: ReleaseChannel,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedAgent {
    pub payload: AgentPayload,
    pub enrollment: Option<EnrollmentSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnrollmentError {
    #[error(transparent)]
    Account(#[from] AccountError),
    #[error(transparent)]
    Binary(#[from] BinaryRefusal),
    #[error(transparent)]
    Release(#[from] ReleaseRefusal),
    /// A production build never places an agent the platform did not publish.
    #[error("no agent release is published for this server")]
    Unpublished,
}

impl EnrollmentError {
    pub fn code(&self) -> &str {
        match self {
            Self::Account(error) if error.code() == "offline" => "disconnected",
            Self::Account(error) => error.code(),
            Self::Binary(refusal) => refusal.code(),
            Self::Release(_) => "bad_signature",
            Self::Unpublished => "internal",
        }
    }
}

pub struct EnrollmentDeps<'a> {
    pub account: &'a Account,
    /// The agent the app carries, for a development build.
    pub embedded: &'a dyn Fn(&str) -> Result<AgentPayload, BinaryRefusal>,
    pub build: BuildKind,
    pub release_key: &'a str,
    /// The install that follows asks for platform-managed things (tunnel, subdomain) by this id.
    pub bind: &'a dyn Fn(&str, &str),
    pub host_fingerprint: &'a dyn Fn(&Server) -> Option<String>,
}

pub fn summary_of(enrollment: &Enrollment) -> EnrollmentSummary {
    EnrollmentSummary {
        server_id: enrollment.server_id.clone(),
        version: enrollment.release.version.clone(),
        channel: enrollment.release.channel,
        available: !enrollment.release.url.is_empty(),
    }
}

/// Ed25519 fingerprint: the platform refuses a token traded with any other host key than the pinned one.
pub fn enroll_input(
    server: &Server,
    arch: &str,
    device_id: &str,
    ed25519: Option<String>,
) -> EnrollInput {
    EnrollInput {
        device_id: device_id.to_owned(),
        host: server.host.clone(),
        port: u16::try_from(server.port).ok(),
        ssh_user: Some(if server.user.is_empty() {
            "root".to_owned()
        } else {
            server.user.clone()
        }),
        fingerprint: ed25519,
        probe: EnrollProbe {
            arch: arch.to_owned(),
        },
    }
}

fn carried(
    enrollment: Option<&Enrollment>,
    arch: &str,
    deps: &EnrollmentDeps<'_>,
) -> Result<PreparedAgent, EnrollmentError> {
    if deps.build != BuildKind::Development {
        return Err(EnrollmentError::Unpublished);
    }

    Ok(PreparedAgent {
        payload: (deps.embedded)(arch)?,
        enrollment: enrollment.map(summary_of),
    })
}

fn from_platform(
    enrollment: &Enrollment,
    arch: &str,
    deps: &EnrollmentDeps<'_>,
) -> Result<AgentPayload, EnrollmentError> {
    let release = &enrollment.release;
    let bytes = deps.account.release_bytes(&release.version, arch)?;
    let sha256 = check_agent_release(
        &bytes,
        &ReleaseFingerprint {
            version: release.version.clone(),
            arch: arch.to_owned(),
            sha256: release.sha256.clone(),
            signature: release.signature.clone(),
        },
        deps.release_key,
    )?;

    Ok(AgentPayload {
        arch: arch.to_owned(),
        version: release.version.clone(),
        signature: Some(release.signature.clone()),
        path: format!("pupitred {}", release.version),
        sha256,
        content: bytes,
    })
}

/// A retry after a failed push reuses the held enrolment rather than buying a second seat.
fn enrolment(
    server: &Server,
    arch: &str,
    device_id: &str,
    deps: &EnrollmentDeps<'_>,
) -> Result<Enrollment, EnrollmentError> {
    let held = ServerGrant::read(server).and_then(|grant| deps.account.held_enrollment(&grant.id));

    if let Some(held) = held {
        log::debug!(
            "agent-binary enrolment-held {} {}",
            server.id,
            held.release.version
        );

        return Ok(held);
    }

    let ed25519 = (deps.host_fingerprint)(server);

    Ok(deps
        .account
        .enroll(&enroll_input(server, arch, device_id, ed25519))?)
}

pub fn prepare_agent(
    server: &Server,
    arch: &str,
    deps: &EnrollmentDeps<'_>,
) -> Result<PreparedAgent, EnrollmentError> {
    deps.account.guard()?;

    let Some(device) = deps.account.state().view.device else {
        return carried(None, arch, deps);
    };

    let enrollment = enrolment(server, arch, &device.id, deps)?;

    (deps.bind)(&server.id, &enrollment.server_id);

    if enrollment.release.url.is_empty() {
        return carried(Some(&enrollment), arch, deps);
    }

    Ok(PreparedAgent {
        payload: from_platform(&enrollment, arch, deps)?,
        enrollment: Some(summary_of(&enrollment)),
    })
}
