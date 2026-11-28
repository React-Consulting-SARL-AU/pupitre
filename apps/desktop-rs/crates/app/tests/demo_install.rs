use std::sync::{Arc, Mutex};

use agent_client::{
    AgentClient, Call, ChannelState, ClientOptions, Purpose, SshLauncher, SshTarget,
};
use contract::Event;
use futures::executor::block_on;
use serde_json::{Value, json};

const SERVER: &str = "demo-labo";

type Seen<T> = Arc<Mutex<Vec<T>>>;

fn held<T>(seen: &Seen<T>) -> std::sync::MutexGuard<'_, Vec<T>> {
    seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The same wiring `--demo` uses, with the channel changes kept for the test to read.
fn demo_client(state: &std::path::Path, changes: Seen<(Purpose, ChannelState)>) -> AgentClient {
    let state = state.display().to_string();
    let launcher = SshLauncher::new(env!("CARGO_BIN_EXE_pupitre"), move |server, _| {
        Some(SshTarget {
            args: vec!["--demo-agent".to_owned(), server.to_owned(), state.clone()],
            remote: "pupitred serve".to_owned(),
        })
    });
    let options = ClientOptions {
        on_channel: Arc::new(move |_, purpose, state| held(&changes).push((purpose, state))),
        ..ClientOptions::default()
    };

    AgentClient::new(Arc::new(launcher), options)
}

fn install(client: &AgentClient, modules: Value, steps: Seen<String>) -> Value {
    let call = Call::new().on_event(move |event: Event| {
        if event.event == "step" {
            held(&steps).push(format!(
                "{} {} {}",
                event.text("module").unwrap_or_default(),
                event.text("step").unwrap_or_default(),
                event.text("status").unwrap_or_default()
            ));
        }
    });

    block_on(client.request(
        SERVER,
        "install",
        Some(json!({ "modules": modules, "config": {}, "secrets_stdin": false })),
        call,
    ))
    .unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn an_install_cut_midway_comes_back_and_ends_on_its_verdict_then_a_replay_passes() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let changes: Seen<(Purpose, ChannelState)> = Arc::default();
    let client = demo_client(folder.path(), changes.clone());
    let steps: Seen<String> = Arc::default();
    let verdict = install(
        &client,
        json!(["tool.legacy", "runtime.java"]),
        steps.clone(),
    );

    assert_eq!(verdict["failed"], json!(["runtime.java"]));
    assert_eq!(
        *held(&changes),
        vec![
            (Purpose::Privileged, ChannelState::Open),
            (Purpose::Privileged, ChannelState::Lost),
            (Purpose::Privileged, ChannelState::Open),
        ]
    );

    let told = held(&steps).clone();

    assert_eq!(told[0], "tool.legacy install-packages start");
    assert!(told.contains(&"tool.legacy write-config ok".to_owned()));
    assert!(told.contains(&"runtime.java install-mise ok".to_owned()));
    assert_eq!(
        told.last().map(String::as_str),
        Some("runtime.java install-java fail")
    );

    let again: Seen<String> = Arc::default();
    let replayed = install(&client, json!(["runtime.java"]), again.clone());

    assert_eq!(replayed["failed"], json!([]));
    assert_eq!(
        held(&again).last().map(String::as_str),
        Some("runtime.java write-gradle-properties ok")
    );
    assert_eq!(held(&changes).len(), 3);
}
