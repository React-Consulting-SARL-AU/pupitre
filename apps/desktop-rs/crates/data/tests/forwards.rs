#![allow(clippy::unwrap_used)]

use std::fs;

use pupitre_data::forwards::{ForwardMemory, KeptForward};

fn kept(server_id: &str, remote_port: u16, local_port: u16) -> KeptForward {
    KeptForward {
        server_id: server_id.to_owned(),
        remote_port,
        local_port,
        label: "db".to_owned(),
    }
}

#[test]
fn recalls_the_local_port_of_each_remote_port_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forwards.json");

    let mut memory = ForwardMemory::open(&path).unwrap();
    memory.remember("srv-1", 5432, 15432).unwrap();
    memory.remember("srv-1", 3306, 13306).unwrap();

    let reopened = ForwardMemory::open(&path).unwrap();

    assert_eq!(reopened.recall("srv-1", 5432), Some(15432));
    assert_eq!(reopened.recall("srv-2", 5432), None);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n  \"version\": 2,\n  \"kept\": [],\n  \"ports\": {\n    \"srv-1\": {\n      \"3306\": 13306,\n      \"5432\": 15432\n    }\n  }\n}\n"
    );
}

#[test]
fn reads_an_electron_file_and_drops_what_is_not_a_port() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forwards.json");
    fs::write(
        &path,
        r#"{"version":1,"ports":{"srv-1":{"5432":15432,"0":1,"80":70000},"srv-2":"x"}}"#,
    )
    .unwrap();

    let memory = ForwardMemory::open(&path).unwrap();

    assert_eq!(memory.recall("srv-1", 5432), Some(15432));
    assert_eq!(memory.recall("srv-1", 80), None);
    assert!(memory.kept().is_empty());
}

#[test]
fn keeps_one_forward_per_remote_port_and_releases_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forwards.json");
    let mut memory = ForwardMemory::open(&path).unwrap();

    memory.keep(kept("srv-1", 5432, 15432)).unwrap();
    memory.keep(kept("srv-1", 5432, 25432)).unwrap();
    memory.keep(kept("srv-2", 6379, 16379)).unwrap();

    assert_eq!(
        memory.kept(),
        &[kept("srv-1", 5432, 25432), kept("srv-2", 6379, 16379)]
    );

    memory.release("srv-1", 5432).unwrap();
    memory.forget("srv-1").unwrap();

    assert_eq!(
        ForwardMemory::open(&path).unwrap().kept(),
        &[kept("srv-2", 6379, 16379)]
    );
}

#[test]
fn writes_kept_entries_in_the_order_electron_writes_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forwards.json");
    let mut memory = ForwardMemory::open(&path).unwrap();

    memory.keep(kept("srv-1", 5432, 15432)).unwrap();

    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n  \"version\": 2,\n  \"kept\": [\n    {\n      \"label\": \"db\",\n      \"localPort\": 15432,\n      \"remotePort\": 5432,\n      \"serverId\": \"srv-1\"\n    }\n  ],\n  \"ports\": {}\n}\n"
    );
}
