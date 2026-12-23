use crate::schema::{HelloResult, Process, ProcessState, Project, ProjectState};

impl Project {
    /// A library or a folder other projects use: nothing to start, so neither up nor stopped.
    pub fn is_bare(&self) -> bool {
        self.processes.is_empty()
    }

    pub fn ram_mb(&self) -> u64 {
        self.processes
            .iter()
            .filter_map(|process| process.ram_mb)
            .sum()
    }

    /// Null from an agent without an access gate: nothing to show as guarded.
    pub fn guarded(&self, process: &Process) -> Option<bool> {
        let protected = self.protected?;

        Some(process.protected.unwrap_or(protected))
    }
}

impl Process {
    pub fn last_port(&self) -> u16 {
        let span = self.port_span.unwrap_or(1).max(1);

        self.port.saturating_add(span - 1)
    }
}

impl From<ProcessState> for ProjectState {
    fn from(state: ProcessState) -> Self {
        match state {
            ProcessState::Online => Self::Online,
            ProcessState::Starting => Self::Starting,
            ProcessState::Failed => Self::Failed,
            ProcessState::Stopped => Self::Stopped,
            ProcessState::Down => Self::Down,
            ProcessState::External => Self::External,
            ProcessState::Service => Self::Service,
        }
    }
}

impl ProjectState {
    /// A partial project counts: it has processes to stop and a restart to offer.
    pub fn is_running(self) -> bool {
        matches!(
            self,
            Self::Online | Self::Service | Self::External | Self::Partial
        )
    }

    /// A start can hang and a failed process can keep its window open: both still hold something to stop.
    pub fn is_stoppable(self) -> bool {
        self.is_running() || matches!(self, Self::Starting | Self::Failed)
    }
}

impl HelloResult {
    /// An agent that lists no capability predates the list: everything is let through.
    pub fn allows(&self, cmd: &str) -> bool {
        self.capabilities.is_empty() || self.capabilities.iter().any(|held| held == cmd)
    }
}
