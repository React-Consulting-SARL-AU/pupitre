pub mod agent_binary;
mod channel;
mod client;
mod error;
pub mod gate;
pub mod key_install;
pub mod knock;
mod launch;
pub mod probe;
pub mod reach;
pub mod replay;
mod resume;
mod routing;
pub mod ssh_run;

pub use channel::EventSink;
pub use client::{AgentClient, Backoff, Call, ChannelState, ClientOptions};
pub use error::{CallError, Refusal};
pub use launch::{
    FILES_LANES, Launcher, Purpose, REMOVAL_LANES, SUDO_PROMPT, Spawned, SshLauncher, SshTarget,
    privileged_serve_as,
};
pub use routing::{purpose_of, timeout_of};

pub const SERVE_COMMAND: &str = "pupitred serve";

/// serve must run as root to read the 0600 token and licence cache; `dev` gets it through passwordless sudo.
pub fn serve_as(user: &str) -> String {
    if user == "root" {
        SERVE_COMMAND.to_owned()
    } else {
        format!("sudo -n {SERVE_COMMAND}")
    }
}
