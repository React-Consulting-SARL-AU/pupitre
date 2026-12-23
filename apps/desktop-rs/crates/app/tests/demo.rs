use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use agent_client::{AgentClient, Call, ClientOptions, SshLauncher, SshTarget};
use contract::{ProjectState, SnapshotResult};
use futures::executor::block_on;
use futures::future::{Either, select};
use serde_json::json;

const SERVER: &str = "demo-atelier";

/// The same wiring `--demo` uses: each channel is this binary again, answering as the agent.
fn demo_client(state: &std::path::Path) -> AgentClient {
    std::fs::write(state.join("epoch"), "0").unwrap_or_else(|error| panic!("{error}"));

    let state = state.display().to_string();
    let launcher = SshLauncher::new(env!("CARGO_BIN_EXE_pupitre"), move |server, _| {
        Some(SshTarget {
            args: vec!["--demo-agent".to_owned(), server.to_owned(), state.clone()],
            remote: "pupitred serve".to_owned(),
        })
    });

    AgentClient::new(Arc::new(launcher), ClientOptions::default())
}

fn state_of(snapshot: &SnapshotResult, name: &str) -> Option<ProjectState> {
    snapshot
        .projects
        .iter()
        .find(|project| project.name == name)
        .map(|project| project.state)
}

#[test]
fn a_gesture_on_the_control_channel_shows_on_the_beat() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let client = demo_client(folder.path());
    let read =
        || block_on(client.call::<SnapshotResult>(SERVER, "snapshot", (), Call::new().polled()));

    assert_eq!(
        read().ok().and_then(|s| state_of(&s, "flyleaf-api")),
        Some(ProjectState::Online)
    );

    let stopped = block_on(client.request(
        SERVER,
        "project.down",
        Some(json!({ "name": "flyleaf-api" })),
        Call::new(),
    ));

    assert!(stopped.is_ok());
    assert_eq!(
        read().ok().and_then(|s| state_of(&s, "flyleaf-api")),
        Some(ProjectState::Stopped)
    );

    let started = block_on(client.request(
        SERVER,
        "project.up",
        Some(json!({ "name": "flyleaf-api" })),
        Call::new(),
    ));

    assert!(started.is_ok());
    assert_eq!(
        read().ok().and_then(|s| state_of(&s, "flyleaf-api")),
        Some(ProjectState::Starting)
    );

    let refused = block_on(client.request(
        SERVER,
        "project.up",
        Some(json!({ "name": "vite-starter" })),
        Call::new(),
    ));

    assert_eq!(
        refused.map_err(|error| error.code().to_owned()),
        Err("bad_request".to_owned())
    );
}

#[test]
fn a_followed_journal_brings_tens_of_thousands_of_lines_then_keeps_streaming() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let client = demo_client(folder.path());
    let lines = Arc::new(AtomicUsize::new(0));
    let counted = lines.clone();

    let follow = client.request(
        SERVER,
        "project.logs",
        Some(json!({ "name": "flyleaf-api", "process": "flyleaf-api", "lines": 20000, "follow": true })),
        Call::new().on_event(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
    );

    // A loaded machine reads the flood slowly: the wait ends on the count, the limit only bounds a stuck run.
    let received = lines.clone();
    let flooded = async move {
        let limit = Instant::now() + Duration::from_secs(60);

        while received.load(Ordering::SeqCst) <= 20_000 && Instant::now() < limit {
            async_io::Timer::after(Duration::from_millis(50)).await;
        }
    };
    let outcome = block_on(select(Box::pin(follow), Box::pin(flooded)));
    let still_following = matches!(outcome, Either::Right(_));

    drop(outcome);

    assert!(still_following);
    assert!(lines.load(Ordering::SeqCst) > 20_000);
}

#[test]
fn a_service_stopped_from_its_page_reads_stopped_on_the_beat() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let client = demo_client(folder.path());
    let service_state = || {
        block_on(client.call::<SnapshotResult>(SERVER, "snapshot", (), Call::new().polled()))
            .ok()
            .and_then(|snapshot| {
                snapshot
                    .services
                    .into_iter()
                    .find(|service| service.id == "db.postgres")
            })
            .map(|service| service.state.as_str())
    };

    assert_eq!(service_state(), Some("running"));

    let stopped = block_on(client.request(
        SERVER,
        "service.stop",
        Some(json!({ "id": "db.postgres" })),
        Call::new(),
    ));

    assert!(stopped.is_ok_and(|answer| answer["unit"].is_string()));
    assert_eq!(service_state(), Some("stopped"));
}

#[test]
fn every_project_starts_at_once_under_the_agents_own_word() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let client = demo_client(folder.path());

    let stopped = block_on(client.request(
        SERVER,
        "project.down",
        Some(json!({ "name": "all" })),
        Call::new(),
    ));

    assert!(stopped.is_ok());

    let snapshot =
        block_on(client.call::<SnapshotResult>(SERVER, "snapshot", (), Call::new().polled()))
            .unwrap_or_else(|error| panic!("{error}"));

    assert!(
        snapshot
            .projects
            .iter()
            .all(|project| !project.state.is_running())
    );
}

/// As the app watches a restart: one look every 2 s, the connection dropped after each miss.
#[test]
fn a_restarted_server_still_answers_then_goes_and_is_found_again_soon_after_its_return() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let client = demo_client(folder.path());
    let uptime = || {
        block_on(client.call::<SnapshotResult>(SERVER, "snapshot", (), Call::new().polled()))
            .ok()
            .map(|snapshot| snapshot.machine.uptime_s)
    };
    let before = uptime().unwrap_or_else(|| panic!("no first snapshot"));

    assert!(block_on(client.request(SERVER, "reboot", None, Call::new())).is_ok());

    let asked = Instant::now();

    client.close(SERVER);
    assert_eq!(uptime(), Some(before));

    let mut missed = 0;

    let back = loop {
        assert!(asked.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_secs(2));

        match uptime() {
            None => {
                missed += 1;
                client.close(SERVER);
            }
            Some(uptime) if uptime < before => break asked.elapsed(),
            Some(_) => {}
        }
    };

    assert!(missed > 0);
    assert!(back < Duration::from_secs(20), "found again after {back:?}");
}
