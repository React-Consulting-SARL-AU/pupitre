use std::time::Duration;

use contract::AgentError;

/// What this side of the channel concluded on its own; the screen words each one, the agent never sees them.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("the connection to the agent dropped: {detail}")]
    Dropped { detail: String },
    #[error("{cmd} did not answer within {} s", .after.as_secs())]
    Timeout { cmd: String, after: Duration },
    #[error("{cmd} was cancelled")]
    Cancelled { cmd: String },
    #[error("the channel to the agent could not open")]
    Unopened,
    #[error("the agent sent a line longer than {limit_mib} MiB")]
    Flooded { limit_mib: usize },
    #[error("agent {agent} does not know {cmd}")]
    Missing { cmd: String, agent: String },
    #[error("the channel was closed by the app")]
    Closed,
    #[error("no server by that name in this computer's list")]
    UnknownServer,
    /// `held` tells a wrong password kept on this computer from none kept at all.
    #[error("sudo refused the password for the privileged channel")]
    SudoRefused { held: bool },
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Dropped { .. } | Self::Unopened | Self::Flooded { .. } | Self::Closed => {
                "disconnected"
            }
            Self::Timeout { .. } => "timeout",
            Self::Cancelled { .. } => "cancelled",
            Self::Missing { .. } => "unknown_command",
            Self::UnknownServer => "bad_request",
            Self::SudoRefused { .. } => "privilege_required",
        }
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum CallError {
    /// The agent's own words, carried untouched: a remedy rewritten here would describe an imagined machine.
    #[error("{}", .0.message)]
    Agent(Box<AgentError>),
    #[error(transparent)]
    Refused(Refusal),
    #[error("the answer to {cmd} is not the contract's shape: {detail}")]
    Shape { cmd: String, detail: String },
}

impl CallError {
    pub fn code(&self) -> &str {
        match self {
            Self::Agent(error) => &error.code,
            Self::Refused(refusal) => refusal.code(),
            Self::Shape { .. } => "internal",
        }
    }

    pub fn is_disconnected(&self) -> bool {
        self.code() == "disconnected"
    }
}

impl From<Refusal> for CallError {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}
