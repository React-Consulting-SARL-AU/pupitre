//! The agent update's real sources: the agent this app carries, the shell probe, and the platform's releases.

use std::rc::Rc;
use std::sync::Arc;

use agent_client::agent_binary::carried_release;
use agent_client::probe::{ProbeFailure, run_shell_probe};
use gpui::App;

use crate::fleet::ssh_config;
use crate::runtime::Runtime;
use crate::runtime::delivery::{PROBE_SCRIPT, PROBE_TIMEOUT, agent_dist};
use crate::stores::account::AccountArea;
use crate::views::updates::store::{ClientRun, Releases, provide};

/// Called once at start, outside the demo, before the banner first reads.
pub fn provide_updates(cx: &mut App) {
    let runtime = Runtime::get(cx);
    let (client, ssh, servers) = (
        runtime.client.clone(),
        runtime.ssh.clone(),
        runtime.servers.clone(),
    );
    let config = Runtime::data_folder(cx).map(|folder| ssh_config(&folder));
    let account = AccountArea::get(cx).read(cx).platform();
    let executor = cx.background_executor().clone();
    let dist = agent_dist();

    let probe = Arc::new(move |server: &str| {
        let config = config.as_ref().ok_or(ProbeFailure::Unreadable)?;
        let target = servers
            .read()
            .ok()
            .and_then(|held| held.iter().find(|held| held.id == server).cloned())
            .ok_or(ProbeFailure::Unreadable)?
            .target(config);

        run_shell_probe(&ssh, &target.args, PROBE_SCRIPT, PROBE_TIMEOUT)
    });
    let published = Arc::new(move |arch: &str| account.latest_agent_release(arch).ok());

    provide(
        Rc::new(ClientRun {
            client,
            carried: Arc::new(move |arch| {
                dist.as_ref().and_then(|dist| carried_release(dist, arch))
            }),
            probe,
            releases: Arc::new(Releases::new(published, executor.clone())),
            executor,
            app_version: env!("CARGO_PKG_VERSION"),
        }),
        cx,
    );
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use gpui::TestAppContext;
    use platform::LatestAgentRelease;

    use super::*;

    #[gpui::test]
    fn a_release_is_fetched_off_the_interface_thread_once_and_read_on_the_next_beat(
        cx: &mut TestAppContext,
    ) {
        let fetched = Arc::new(AtomicUsize::new(0));
        let counter = fetched.clone();
        let releases = Releases::new(
            Arc::new(move |arch: &str| {
                counter.fetch_add(1, Ordering::SeqCst);

                Some(LatestAgentRelease {
                    version: "2.8.0".to_owned(),
                    arch: arch.to_owned(),
                    sha256: "0".to_owned(),
                    signature: "s".to_owned(),
                })
            }),
            cx.executor(),
        );

        assert_eq!(releases.known("amd64"), None);
        assert_eq!(releases.known("amd64"), None);

        crate::testing::settle(&cx.executor());

        assert_eq!(
            releases.known("amd64").map(|release| release.version),
            Some("2.8.0".to_owned())
        );
        assert_eq!(fetched.load(Ordering::SeqCst), 1);
    }
}
