pub mod crash;
pub mod crypt;
pub mod delivery;
pub mod error_reports;
pub mod folder;
pub mod help;
pub mod mcp;
pub mod reenroll;
pub mod secrets;
pub mod sudo;
pub mod updates;

pub use help::contact_support;

use std::path::PathBuf;
use std::sync::Arc;

use agent_client::{AgentClient, Call, SshTarget};
use gpui::{App, Global};
use platform::{Origins, PlatformAddress};

use crate::fleet::{Server, SharedServers, ssh_config};

/// Where the servers and the files come from for this run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Recorded servers answering from inside the app; nothing is written anywhere.
    Demo,
    /// The Electron app's folder, read only.
    Electron(PathBuf),
    /// This app's own folder, read and written.
    Own(PathBuf),
}

/// What every store reaches for and nobody owns: one agent client for every server, and where the files live.
pub struct Runtime {
    pub client: Arc<AgentClient>,
    pub source: Source,
    /// The `ssh` program to launch (`--ssh`, `PUPITRE_SSH`), `ssh` by default.
    pub ssh: PathBuf,
    /// The servers as every connection reads them at connect time; `Servers` keeps it current.
    pub servers: SharedServers,
    pub platform: PlatformAddress,
    /// The reader's home, read once at start: `~/.ssh/config`, the AI clients' files, the downloads folder.
    pub home: PathBuf,
}

impl Global for Runtime {}

/// As Electron's `platform-url.ts` reads it: a packaged build never takes the environment's word.
pub fn platform_address() -> PlatformAddress {
    PlatformAddress {
        packaged: !cfg!(debug_assertions),
        origins: Origins::shared(),
        asked: std::env::var("PUPITRE_PLATFORM_URL").ok(),
        asked_for_agent: std::env::var("PUPITRE_AGENT_PLATFORM_URL").ok(),
    }
}

/// The environment as a folder lookup reads it, its `HOME` the run's own: nothing below it leaves that home.
pub fn home_env(home: PathBuf) -> impl Fn(&str) -> Option<String> {
    let home = home.display().to_string();

    move |name| {
        if name == "HOME" {
            Some(home.clone())
        } else {
            std::env::var(name).ok()
        }
    }
}

/// The agent tells the console what it holds now; a failed sync only leaves the console stale until the daemon's
/// next turn, so nobody waits on it.
pub fn platform_sync(server: &str, cx: &mut App) {
    let client = Runtime::client(cx);
    let server = server.to_owned();

    cx.background_executor()
        .spawn(async move {
            if let Err(error) = client
                .request(&server, "platform.sync", None, Call::new())
                .await
            {
                log::debug!("platform.sync {server}: {error}");
            }
        })
        .detach();
}

impl Runtime {
    pub fn get(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    pub fn client(cx: &App) -> Arc<AgentClient> {
        Self::get(cx).client.clone()
    }

    /// Every path under the reader's home goes through here, never through the environment.
    pub fn home(cx: &App) -> PathBuf {
        Self::get(cx).home.clone()
    }

    /// The own folder's identity for the system; a run on another source registers nothing, the build's is enough.
    pub fn identity(cx: &App) -> system::AppIdentity {
        match Self::own_folder(cx) {
            Some(folder) => folder::app_identity(&folder, &crate::i18n::t(cx).menu),
            None => system::AppIdentity::from_build_env(),
        }
    }

    /// A trial identity, run beside the installed app and named so on every surface it shows.
    pub fn is_trial(cx: &App) -> bool {
        Self::own_folder(cx).is_some_and(|folder| folder::is_trial(&folder))
    }

    pub fn own_folder(cx: &App) -> Option<PathBuf> {
        match &Self::get(cx).source {
            Source::Own(folder) => Some(folder.clone()),
            Source::Demo | Source::Electron(_) => None,
        }
    }

    /// The folder whose `ssh/config` the app's servers are reached through.
    pub fn data_folder(cx: &App) -> Option<PathBuf> {
        match &Self::get(cx).source {
            Source::Own(folder) | Source::Electron(folder) => Some(folder.clone()),
            Source::Demo => None,
        }
    }

    pub fn server(cx: &App, id: &str) -> Option<Server> {
        Self::get(cx)
            .servers
            .read()
            .ok()?
            .iter()
            .find(|server| server.id == id)
            .cloned()
    }

    /// One way for every screen (terminal, forwards, files, editors) to reach a server with `ssh`.
    pub fn ssh_target(cx: &App, id: &str) -> Option<SshTarget> {
        let folder = Self::data_folder(cx)?;

        Self::server(cx, id).map(|server| server.target(&ssh_config(&folder)))
    }

    /// What a person types after `ssh` for this server.
    pub fn ssh_name(cx: &App, id: &str) -> Option<String> {
        Self::server(cx, id).map(|server| server.ssh_name())
    }
}
