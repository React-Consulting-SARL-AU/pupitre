#![allow(clippy::unwrap_used)]

use std::fs;

use pupitre_data::servers::{ServersError, ServersStore, normalise};
use pupitre_data::ssh_config::Origin;
use serde_json::{Value, json};

fn object(value: Value) -> serde_json::Map<String, Value> {
    value.as_object().cloned().unwrap()
}

#[test]
fn reads_an_old_entry_as_a_system_host_and_completes_the_rest() {
    let config = normalise(&object(json!({
        "servers": [
            { "id": "srv-1", "name": "Poste", "host": "dev-vps", "slug": "ignored", "keyPath": "/k" },
            { "id": "srv-2", "name": "Atelier", "host": "203.0.113.10", "origin": "app", "user": "root",
              "port": 0, "slug": "Été Prod", "hostFingerprint": "", "keyPath": "/k/srv-2" }
        ]
    })));

    let [system, app] = config.servers.as_slice() else {
        panic!("two servers expected");
    };

    assert_eq!(system.origin, Origin::System);
    assert_eq!(
        (
            system.slug.as_deref(),
            system.key_path.as_deref(),
            system.user.as_str()
        ),
        (None, None, "")
    );
    assert_eq!(app.port, 22);
    assert_eq!(app.slug.as_deref(), Some("ete-prod"));
    assert_eq!(app.host_fingerprint, None);
    assert_eq!(config.active.as_deref(), Some("srv-1"));
}

#[test]
fn drops_what_must_never_reach_the_ssh_configuration() {
    let config = normalise(&object(json!({
        "active": "srv-bad",
        "servers": [
            { "id": "srv-bad", "name": "x", "host": "h\nProxyCommand x", "origin": "app", "user": "root" },
            { "id": "../x", "name": "x", "host": "h", "origin": "app", "user": "root" },
            { "id": "srv-3", "name": "x", "host": "h", "origin": "app", "user": "-root" },
            { "id": "", "name": "x", "host": "h" },
            { "id": "srv-ok", "name": "x", "host": "h", "origin": "app", "user": "dev" }
        ],
        "dismissed": ["a", "a", "", 3, "b"]
    })));

    let ids: Vec<&str> = config
        .servers
        .iter()
        .map(|server| server.id.as_str())
        .collect();

    assert_eq!(ids, vec!["srv-ok"]);
    assert_eq!(config.active.as_deref(), Some("srv-ok"));
    assert_eq!(config.dismissed, vec!["a", "b"]);
}

#[test]
fn keeps_a_grant_with_an_id_as_written_and_cuts_long_names() {
    let config = normalise(&object(json!({
        "servers": [
            { "id": "s", "name": "n".repeat(80), "host": "h", "origin": "app", "user": "u",
              "grant": { "id": "g1", "status": "granted", "extra": 1 } },
            { "id": "t", "name": "n", "host": "h", "origin": "app", "user": "u", "grant": { "status": "x" } }
        ]
    })));

    assert_eq!(config.servers[0].name.len(), 60);
    assert_eq!(config.servers[0].grant.as_ref().unwrap()["extra"], json!(1));
    assert_eq!(config.servers[1].grant, None);
}

#[test]
fn migrates_writes_back_once_and_keeps_electrons_shape() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("servers.json");
    fs::write(
        &path,
        r#"{"version":3,"active":"srv-1","servers":[{"id":"srv-1","name":"Atelier","host":"203.0.113.10","port":22,"user":"root","origin":"app","keyPath":"/k/srv-1"}],"dismissed":[]}"#,
    )
    .unwrap();

    let store = ServersStore::open(&path).unwrap();

    assert_eq!(
        store.by_id("srv-1").unwrap().slug.as_deref(),
        Some("atelier")
    );
    assert!(dir.path().join("servers.json.r3").exists());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n  \"version\": 4,\n  \"active\": \"srv-1\",\n  \"dismissed\": [],\n  \"servers\": [\n    {\n      \"host\": \"203.0.113.10\",\n      \"id\": \"srv-1\",\n      \"keyPath\": \"/k/srv-1\",\n      \"name\": \"Atelier\",\n      \"origin\": \"app\",\n      \"port\": 22,\n      \"slug\": \"atelier\",\n      \"user\": \"root\"\n    }\n  ]\n}\n"
    );
}

#[test]
fn refuses_to_write_over_an_unreadable_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("servers.json");
    fs::write(&path, "{ broken").unwrap();

    let mut store = ServersStore::open(&path).unwrap();

    assert!(store.read().servers.is_empty());
    assert!(matches!(
        store.write(|current| current.to_document()),
        Err(ServersError::Unreadable(_))
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), "{ broken");
}

#[test]
fn writes_a_patch_through_the_same_rules() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ServersStore::open(dir.path().join("servers.json")).unwrap();

    store
        .write(|current| {
            let mut document = current.to_document();
            document["servers"] =
                json!([{ "id": "a", "name": "A", "host": "h", "origin": "app", "user": "dev" }]);
            document
        })
        .unwrap();

    assert_eq!(store.read().active.as_deref(), Some("a"));
    assert_eq!(
        ServersStore::open(dir.path().join("servers.json"))
            .unwrap()
            .read(),
        store.read()
    );
}
