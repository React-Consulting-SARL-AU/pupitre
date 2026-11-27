use time::macros::datetime;

use super::*;

#[test]
fn a_record_is_written_as_go_indents_it() {
    let record = Record {
        last_run_at: "2026-09-24T03:00:00Z".into(),
        last: Some(Last {
            id: "20260924T030000Z-abcdef".into(),
            key: "pupitre/srv_42/20260924T030000Z-abcdef".into(),
            bytes: 133,
            parts: Some(vec![BackupPart {
                kind: "setup".into(),
                key: "setup.pupitre".into(),
                bytes: 120,
                sha256: "ab".into(),
                ..BackupPart::default()
            }]),
            ..Last::default()
        }),
        ..Record::default()
    };

    let want = r#"{
  "last_run_at": "2026-09-24T03:00:00Z",
  "last": {
    "id": "20260924T030000Z-abcdef",
    "key": "pupitre/srv_42/20260924T030000Z-abcdef",
    "bytes": 133,
    "recipient": "",
    "endpoint": "",
    "bucket": "",
    "parts": [
      {
        "kind": "setup",
        "key": "setup.pupitre",
        "bytes": 120,
        "sha256": "ab"
      }
    ]
  },
  "pending_declarations": []
}
"#;

    assert_eq!(String::from_utf8(record.encode()).unwrap(), want);
    assert_eq!(Record::read(want.as_bytes()).unwrap(), record);
    assert_eq!(record.last_run(), datetime!(2026-09-24 3:00 UTC));
    assert_eq!(Record::default().last_run(), gocompat::time::ZERO);
}

#[test]
fn what_go_left_with_nulls_reads_as_empty() {
    let record = Record::read(br#"{"running_pid": 4242, "pending_declarations": null, "pending_forgets": ["a"]}"#).unwrap();

    assert_eq!(record.running_pid, 4242);
    assert!(record.pending.is_empty());
    assert_eq!(record.forgotten, ["a"]);

    let marker = Marker::read(br#"{"id": "x", "before": null, "location": {"bucket": "backups"}}"#).unwrap();
    assert_eq!((marker.id.as_str(), marker.location.bucket.as_str(), marker.before.as_ref()), ("x", "backups", None));
    assert!(String::from_utf8(marker.encode()).unwrap().contains("\n  \"before\": null\n"), "a nil Go left is written back as Go would");

    let lost = Record::read(br#"{"last": {"id": "x", "parts": null}, "pending_declarations": []}"#).unwrap();
    assert!(String::from_utf8(lost.encode()).unwrap().contains("\"parts\": null"));

    assert!(Record::read(b"not json").is_err());
}

#[test]
fn a_marker_round_trips() {
    let marker = Marker {
        id: "20260924T030000Z-abcdef".into(),
        revert: true,
        started_at: "2026-09-24T03:00:00Z".into(),
        before: Some(vec!["etc/pupitre/install.json".into()]),
        ..Marker::default()
    };

    let encoded = String::from_utf8(marker.encode()).unwrap();

    assert!(encoded.contains("\n  \"revert\": true,\n  \"started_at\": \"2026-09-24T03:00:00Z\",\n  \"installed\": \"\",\n"), "{encoded}");
    assert_eq!(Marker::read(encoded.as_bytes()).unwrap(), marker);
}
