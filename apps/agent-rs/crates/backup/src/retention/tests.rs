use s3::fake::{Fake, NOW};

use super::*;

const PREFIX: &str = "pupitre/srv_42/";

fn seed(bucket: &Fake, id: &str, trigger: &str, at: OffsetDateTime) {
    let prefix = format!("{PREFIX}{id}/");
    bucket.put_object(&format!("{prefix}setup.pupitre"), b"sealed", at);

    if !trigger.is_empty() {
        let manifest = format!(r#"{{"format":1,"id":"{id}","trigger":"{trigger}"}}"#);
        bucket.put_object(&format!("{prefix}{BACKUP_MANIFEST_KEY}"), manifest.as_bytes(), at);
    }
}

fn holds(bucket: &Fake, id: &str) -> bool {
    bucket.keys().iter().any(|key| key.contains(&format!("/{id}/")))
}

/// What a scheduled run prunes, step by step: list, pick, remove, abort what was abandoned.
#[test]
fn pruning_keeps_the_scheduled_backups_asked_for_and_every_manual_one() {
    let bucket = Fake::new("backups");
    let client = bucket.client(true);
    let long = NOW - time::Duration::days(30);
    let current = "20260924T030000Z-abcdef";

    seed(&bucket, "20260801T030000Z-aaaaaa", contract::BACKUP_TRIGGER_MANUAL, long);
    seed(&bucket, "20260901T030000Z-bbbbbb", contract::BACKUP_TRIGGER_SCHEDULE, long);
    seed(&bucket, "20260902T030000Z-cccccc", contract::BACKUP_TRIGGER_SCHEDULE, long);
    seed(&bucket, "20260903T030000Z-dddddd", contract::BACKUP_TRIGGER_SCHEDULE, long);
    seed(&bucket, "20260920T030000Z-eeeeee", "", long);
    seed(&bucket, "20260924T025000Z-ffffff", "", NOW);
    seed(&bucket, current, contract::BACKUP_TRIGGER_SCHEDULE, NOW);
    bucket.put_object(&format!("{PREFIX}not-a-backup/x"), b"left alone", long);
    bucket.begin(&format!("{PREFIX}20260922T030000Z-999999/project-x.pupitre"), NOW - time::Duration::hours(48));
    bucket.begin(&format!("{PREFIX}{current}/project-y.pupitre"), NOW);

    let found = list_backups(&client, PREFIX).unwrap();
    assert_eq!(found.len(), 7);

    let going = expired(found, current, 2, NOW);
    let mut pruned = Vec::new();

    for backup in &going {
        remove(&client, &format!("{PREFIX}{}/", backup.id)).unwrap();

        if backup.manifest {
            pruned.push(backup.id.clone());
        }
    }

    abort_abandoned(&client, PREFIX, NOW).unwrap();

    for (id, kept) in [
        ("20260801T030000Z-aaaaaa", true),
        ("20260901T030000Z-bbbbbb", false),
        ("20260902T030000Z-cccccc", false),
        ("20260903T030000Z-dddddd", true),
        ("20260920T030000Z-eeeeee", false),
        ("20260924T025000Z-ffffff", true),
        (current, true),
        ("not-a-backup", true),
    ] {
        assert_eq!(holds(&bucket, id), kept, "{id}");
    }

    assert_eq!(bucket.open_uploads(), 1, "an upload abandoned for a day must be aborted, today's kept");
    assert_eq!(pruned, ["20260902T030000Z-cccccc", "20260901T030000Z-bbbbbb"]);
}

#[test]
fn the_backup_being_made_is_never_pruned() {
    let found = vec![
        Held { id: "20260924T030000Z-aaaaaa".into(), trigger: contract::BACKUP_TRIGGER_SCHEDULE.into(), manifest: true },
        Held { id: "20260901T030000Z-bbbbbb".into(), trigger: String::new(), manifest: false },
    ];

    assert!(expired(found.clone(), "20260924T030000Z-aaaaaa", 0, NOW).iter().all(|backup| backup.id != "20260924T030000Z-aaaaaa"));
    assert!(expired(found, "20260901T030000Z-bbbbbb", 0, NOW).iter().all(|backup| backup.id != "20260901T030000Z-bbbbbb"));
}

#[test]
fn an_unreadable_manifest_names_no_trigger_and_a_huge_one_is_refused() {
    let bucket = Fake::new("backups");
    let client = bucket.client(true);

    bucket.put_object(&format!("{PREFIX}20260901T030000Z-bbbbbb/{BACKUP_MANIFEST_KEY}"), b"not json", NOW);
    assert_eq!(
        list_backups(&client, PREFIX).unwrap(),
        [Held { id: "20260901T030000Z-bbbbbb".into(), trigger: String::new(), manifest: true }]
    );

    bucket.put_object(&format!("{PREFIX}20260901T030000Z-bbbbbb/{BACKUP_MANIFEST_KEY}"), &vec![b' '; MANIFEST_LIMIT + 1], NOW);
    assert!(matches!(fetch_manifest(&client, &format!("{PREFIX}20260901T030000Z-bbbbbb")), Err(ManifestError::TooLarge)));

    bucket.refuse("ListObjectsV2", 403, "AccessDenied");
    assert_eq!(list_backups(&client, PREFIX).unwrap_err().kind(), s3::Kind::Denied);
}
