#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;

use pupitre_data::transfers::{
    Direction, Status, StoredTransfer, Tool, TransferKind, TransferStore, remote_relative,
};

fn transfer(id: &str, status: Status) -> StoredTransfer {
    StoredTransfer {
        id: id.to_owned(),
        server_id: "srv-1".to_owned(),
        direction: Direction::Upload,
        kind: TransferKind::File,
        name: "shop.sql".to_owned(),
        remote_path: "dumps/shop.sql".to_owned(),
        local_path: PathBuf::from("/Users/ada/shop.sql"),
        tool: Tool::Rsync,
        status,
        done: 52_428_800,
        total: Some(200_000_000),
        attempt: 1,
        started_at: 1_700_000_000_000,
    }
}

#[test]
fn keeps_remote_paths_under_the_agents_root() {
    assert_eq!(
        remote_relative("dumps/shop.sql/").as_deref(),
        Some("dumps/shop.sql")
    );
    assert_eq!(remote_relative("").as_deref(), Some(""));

    for refused in ["/etc/passwd", "a/../b", "a//b", "./a", "a\nb", "a\0b"] {
        assert_eq!(remote_relative(refused), None, "{refused:?}");
    }
}

#[cfg(unix)]
#[test]
fn writes_what_is_left_to_do_and_reads_it_back_paused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("transfers.json");
    let mut store = TransferStore::open(&path);

    store
        .persist(&[
            transfer("t1", Status::Running),
            transfer("t2", Status::Done),
        ])
        .unwrap();

    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n  \"version\": 1,\n  \"transfers\": [\n    {\n      \"attempt\": 1,\n      \"direction\": \"upload\",\n      \"done\": 52428800,\n      \"endedAt\": null,\n      \"id\": \"t1\",\n      \"kind\": \"file\",\n      \"localPath\": \"/Users/ada/shop.sql\",\n      \"name\": \"shop.sql\",\n      \"remotePath\": \"dumps/shop.sql\",\n      \"serverId\": \"srv-1\",\n      \"startedAt\": 1700000000000,\n      \"status\": \"running\",\n      \"tool\": \"rsync\",\n      \"total\": 200000000\n    }\n  ]\n}\n"
    );

    let restored = TransferStore::open(&path).restore().unwrap();

    assert_eq!(restored, vec![transfer("t1", Status::Paused)]);
}

#[cfg(unix)]
#[test]
fn drops_entries_it_cannot_trust_and_fills_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("transfers.json");
    fs::write(
        &path,
        r#"{"version":1,"transfers":[
            {"id":"a","serverId":"s","direction":"download","kind":"dir","localPath":"/tmp/x","remotePath":"x"},
            {"id":"a","serverId":"s","direction":"download","kind":"dir","localPath":"/tmp/y","remotePath":"y"},
            {"id":"b","serverId":"s","direction":"sideways","kind":"dir","localPath":"/tmp/x","remotePath":"x"},
            {"id":"c","serverId":"s","direction":"upload","kind":"file","localPath":"relative","remotePath":"x"},
            {"id":"d","serverId":"s","direction":"upload","kind":"file","localPath":"/tmp/x","remotePath":"/abs"}
        ]}"#,
    )
    .unwrap();

    let restored = TransferStore::open(&path).restore().unwrap();

    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].name, "x");
    assert_eq!(restored[0].tool, Tool::Rsync);
    assert_eq!((restored[0].done, restored[0].total), (0, None));
}

#[test]
fn leaves_a_file_written_by_a_newer_version_intact() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("transfers.json");
    let newer = r#"{"transfers":[{"id":"x","shape":"unknown"}],"version":2}"#;
    fs::write(&path, newer).unwrap();

    let mut store = TransferStore::open(&path);

    assert!(store.restore().unwrap().is_empty());
    store.persist(&[transfer("t1", Status::Queued)]).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), newer);
}

#[test]
fn sets_an_unreadable_file_aside_and_starts_empty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("transfers.json");
    fs::write(&path, "{ broken").unwrap();

    assert!(TransferStore::open(&path).restore().unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(dir.path().join("transfers.json.corrupt")).unwrap(),
        "{ broken"
    );
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("\"transfers\": []")
    );
}
