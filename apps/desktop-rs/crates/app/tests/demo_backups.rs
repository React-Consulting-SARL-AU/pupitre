//! The demo's backups over the real wire: the client, `ssh` replaced by this binary, the secrets on their own line.

use std::sync::{Arc, Mutex};

use agent_client::{AgentClient, Call, ClientOptions, SshLauncher, SshTarget};
use contract::Event;
use futures::executor::block_on;
use serde_json::{Value, json};

type Seen = Arc<Mutex<Vec<String>>>;

fn demo_client(state: &std::path::Path) -> AgentClient {
    let state = state.display().to_string();
    let launcher = SshLauncher::new(env!("CARGO_BIN_EXE_pupitre"), move |server, _| {
        Some(SshTarget {
            args: vec!["--demo-agent".to_owned(), server.to_owned(), state.clone()],
            remote: "pupitred serve".to_owned(),
        })
    });

    AgentClient::new(Arc::new(launcher), ClientOptions::default())
}

fn steps(seen: &Seen) -> Call {
    let seen = seen.clone();

    Call::new().on_event(move |event: Event| {
        if event.event == "step" && event.text("status") == Some("ok") {
            seen.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(event.text("step").unwrap_or_default().to_owned());
        }
    })
}

fn ask(client: &AgentClient, server: &str, cmd: &str, params: Value, call: Call) -> Value {
    block_on(client.request(server, cmd, Some(params), call))
        .unwrap_or_else(|error| panic!("{cmd}: {error}"))
}

#[test]
fn a_backup_goes_back_through_its_configuration_then_its_data_with_the_key_on_its_own_line() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let client = demo_client(folder.path());
    let seen: Seen = Arc::default();
    let secrets =
        json!({ "access_key_id": "id", "secret_access_key": "key", "private_key": "private" });
    let location = json!({
        "endpoint": "https://0f1e2d3c4b5a69788796a5b4c3d2e1f0.r2.cloudflarestorage.com",
        "region": "auto",
        "bucket": "atelier-backups",
        "key": "pupitre/demo-atelier/20261126T164501Z-b81d07/manifest.json",
        "path_style": true,
    });

    let setup = ask(
        &client,
        "demo-atelier",
        "backup.restore.setup",
        json!({ "location": location, "revert": true, "secrets_stdin": true }),
        steps(&seen).secrets(secrets.clone()),
    );

    assert_eq!(setup["id"], "20261126T164501Z-b81d07");
    assert!(
        seen.lock()
            .map(|seen| seen.contains(&"stop-projects".to_owned()))
            .unwrap_or_default()
    );

    let data = ask(
        &client,
        "demo-atelier",
        "backup.restore.data",
        json!({ "location": location, "parts": ["home.pupitre"], "secrets_stdin": true }),
        steps(&seen).secrets(secrets),
    );

    assert_eq!(data["restored"], json!(["home.pupitre"]));
    assert!(
        seen.lock()
            .map(|seen| seen.contains(&"routes".to_owned()))
            .unwrap_or_default()
    );
}

#[test]
fn a_reset_uninstalls_the_module_and_the_server_asks_for_the_setup_again() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let client = demo_client(folder.path());
    let seen: Seen = Arc::default();

    assert_eq!(
        ask(
            &client,
            "demo-atelier",
            "backup.status",
            json!({}),
            Call::new()
        )["configured"],
        true
    );

    let catalog = ask(&client, "demo-atelier", "catalog", json!({}), Call::new());

    assert!(
        catalog["modules"]
            .as_array()
            .is_some_and(|modules| modules.iter().any(|module| module["id"] == "core.backup"))
    );

    ask(
        &client,
        "demo-atelier",
        "uninstall",
        json!({ "modules": ["core.backup"] }),
        steps(&seen),
    );

    assert_eq!(
        ask(
            &client,
            "demo-atelier",
            "backup.status",
            json!({}),
            Call::new()
        )["configured"],
        false
    );
}
