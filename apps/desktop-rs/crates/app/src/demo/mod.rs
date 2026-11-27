//! The app with no server at all: each channel's `ssh` is this binary again, answering from recorded state.

mod agent;
mod areas;
mod events;
mod logs;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use agent_client::{SshLauncher, SshTarget};

use crate::fleet::{Fleet, Grant, Organization, Origin, Server};

pub use agent::serve;
#[cfg(test)]
pub(crate) use agent::{recorded_history, recording};

pub const AGENT_FLAG: &str = "--demo-agent";

pub(crate) const RECORDINGS: [(&str, &str); 2] = [
    ("demo-atelier", include_str!("../../demo/atelier.json")),
    ("demo-labo", include_str!("../../demo/labo.json")),
];

pub fn fleet() -> Fleet {
    let server = |id: &str, name: &str, host: &str, organization: Option<&str>| Server {
        id: id.to_owned(),
        name: name.to_owned(),
        host: host.to_owned(),
        port: 22,
        user: "dev".to_owned(),
        origin: Origin::App,
        slug: Some(id.trim_start_matches("demo-").to_owned()),
        key_path: None,
        grant: organization.map(|name| Grant {
            id: Some(id.to_owned()),
            organization: Some(Organization {
                name: name.to_owned(),
            }),
        }),
    };

    Fleet {
        revision: crate::fleet::SERVERS_REVISION,
        servers: vec![
            server(
                "demo-atelier",
                "Atelier",
                "203.0.113.10",
                Some("Studio Lumen"),
            ),
            server("demo-labo", "Laboratoire", "198.51.100.7", None),
        ],
        active: Some("demo-atelier".to_owned()),
    }
}

/// A folder of its own per run, where the channels of one demo server agree on what runs.
pub fn state_folder() -> std::io::Result<PathBuf> {
    let folder = std::env::temp_dir().join(format!("pupitre-demo-{}", std::process::id()));

    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("epoch"), now_ms().to_string())?;

    Ok(folder)
}

/// Every server answers from this binary: a recorded one from its recording, one added in the demo as a fresh machine.
pub fn launcher(program: PathBuf, state: &Path) -> SshLauncher {
    let state = state.display().to_string();

    SshLauncher::new(program, move |server, _| {
        Some(SshTarget {
            args: vec![AGENT_FLAG.to_owned(), server.to_owned(), state.clone()],
            remote: agent_client::SERVE_COMMAND.to_owned(),
        })
    })
}

/// The arguments after `--demo-agent`, wherever ssh's own options put it.
pub fn agent_arguments(arguments: &[String]) -> Option<(String, PathBuf)> {
    let at = arguments
        .iter()
        .position(|argument| argument == AGENT_FLAG)?;
    let server = arguments.get(at + 1)?.clone();
    let state = PathBuf::from(arguments.get(at + 2)?);

    Some((server, state))
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_arguments_are_found_after_ssh_options() {
        let arguments: Vec<String> = [
            "-o",
            "BatchMode=yes",
            "-o",
            "ServerAliveInterval=15",
            AGENT_FLAG,
            "demo-labo",
            "/tmp/state",
            "pupitred serve",
        ]
        .iter()
        .map(|argument| argument.to_string())
        .collect();

        assert_eq!(
            agent_arguments(&arguments),
            Some(("demo-labo".to_owned(), PathBuf::from("/tmp/state")))
        );
    }

    #[test]
    fn every_demo_server_has_its_recording() {
        for server in fleet().servers {
            assert!(RECORDINGS.iter().any(|(id, _)| *id == server.id));
        }
    }
}
