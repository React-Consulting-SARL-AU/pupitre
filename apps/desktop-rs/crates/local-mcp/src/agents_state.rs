use crate::clients::ClientState;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineEntry {
    pub server_name: String,
    pub entry: String,
}

/// What the local agents settings page reads back: the preference, and what each client really holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalAgentsState {
    pub enabled: bool,
    /// Changes run without the app's allow dialog.
    pub unattended: bool,
    /// False on Windows: the app's server rides a Unix socket.
    pub supported: bool,
    pub clients: Vec<ClientState>,
    pub machines: Vec<MachineEntry>,
}

pub const LOCAL_AGENTS_SUPPORTED: bool = cfg!(unix);
